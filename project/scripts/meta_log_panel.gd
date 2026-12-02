extends Control
class_name MetaLogPanel
## Log 文本履历（虚拟化固定 6 行池，运行期严格 0 add_child）：
## 1. 履历缓冲驻留 Rust VM（上限 200 条），前端仅按当前 offset 拉取 6 条覆写固定行节点；
## 2. 右侧配备滚动滑块与 顶 / 上 / 下 / 底 按钮，支持鼠标滚轮与触控翻页；
## 3. 带语音行显示重播按钮，点击走 VOICE 通道重播，关闭 Log 即停。

signal close_requested

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const VISIBLE_ROWS := 6

const LAYOUT_PRESET_576P := {
	"w": 1024.0, "h": 576.0,
	"top_h": 46.0, "title_pos": Vector2(22.0, 8.0), "title_sz": Vector2(300.0, 30.0), "title_font": 21,
	"info_pos": Vector2(360.0, 12.0), "info_sz": Vector2(460.0, 24.0), "info_font": 14,
	"close_pos": Vector2(856.0, 7.0), "close_sz": Vector2(146.0, 32.0), "close_font": 14,
	"row_x": 24.0, "row_y0": 56.0, "row_step": 84.0, "row_w": 906.0, "row_h": 78.0,
	"sp_pos": Vector2(14.0, 6.0), "sp_sz": Vector2(154.0, 26.0), "sp_font": 16,
	"vbtn_pos": Vector2(14.0, 40.0), "vbtn_sz": Vector2(78.0, 28.0),
	"body_pos": Vector2(178.0, 8.0), "body_sz": Vector2(714.0, 64.0), "body_font": 16,
	"scroll_x": 944.0, "scroll_w": 58.0, "scroll_btn_h": 34.0,
	"top_btn_y": 56.0, "up_btn_y": 96.0, "slider_pos": Vector2(958.0, 138.0), "slider_sz": Vector2(30.0, 338.0),
	"down_btn_y": 482.0, "bot_btn_y": 522.0,
}
const LAYOUT_PRESET_720P := {
	"w": 1280.0, "h": 720.0,
	"top_h": 54.0, "title_pos": Vector2(28.0, 10.0), "title_sz": Vector2(360.0, 34.0), "title_font": 25,
	"info_pos": Vector2(420.0, 15.0), "info_sz": Vector2(640.0, 26.0), "info_font": 16,
	"close_pos": Vector2(1088.0, 9.0), "close_sz": Vector2(166.0, 36.0), "close_font": 16,
	"row_x": 28.0, "row_y0": 66.0, "row_step": 106.0, "row_w": 1144.0, "row_h": 98.0,
	"sp_pos": Vector2(18.0, 10.0), "sp_sz": Vector2(190.0, 30.0), "sp_font": 19,
	"vbtn_pos": Vector2(18.0, 50.0), "vbtn_sz": Vector2(94.0, 34.0),
	"body_pos": Vector2(220.0, 10.0), "body_sz": Vector2(906.0, 80.0), "body_font": 19,
	"scroll_x": 1190.0, "scroll_w": 66.0, "scroll_btn_h": 40.0,
	"top_btn_y": 66.0, "up_btn_y": 114.0, "slider_pos": Vector2(1206.0, 164.0), "slider_sz": Vector2(34.0, 440.0),
	"down_btn_y": 614.0, "bot_btn_y": 662.0,
}

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _is_720p_layout: bool = false

var _total_entries: int = 0
var _scroll_offset: int = 0 # 0 = 最新一条在最底部（get_backlog_page 倒序偏移）
var _top_bar: ColorRect = null
var _title_lbl: Label = null
var _close_btn: Button = null
var _scroll_btns: Dictionary = {}
var _rows: Array[Dictionary] = []
var _info_label: Label = null
var _slider: VSlider = null
var _syncing_slider: bool = false
var _runtime_add_child_count: int = 0


func _ready() -> void:
	name = "LogPanel"
	mouse_filter = Control.MOUSE_FILTER_STOP
	visible = false
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	gui_input.connect(_on_panel_gui_input)
	_font = load(FONT_PATH)
	_build_ui()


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


func _make_btn(bname: String, txt: String, font_sz: int = 14) -> Button:
	var btn := Button.new()
	btn.name = bname
	btn.text = txt
	btn.mouse_filter = Control.MOUSE_FILTER_STOP
	btn.focus_mode = Control.FOCUS_NONE
	if _font != null:
		btn.add_theme_font_override("font", _font)
	btn.add_theme_font_size_override("font_size", font_sz)
	btn.add_theme_color_override("font_color", Color(0.96, 0.98, 1.0, 1.0))
	btn.add_theme_color_override("font_hover_color", Color(1.0, 0.90, 0.45, 1.0))
	var sn := StyleBoxFlat.new()
	sn.bg_color = Color(0.12, 0.16, 0.25, 0.92)
	sn.border_color = Color(0.60, 0.70, 0.86, 0.65)
	sn.set_border_width_all(1)
	sn.set_corner_radius_all(4)
	var sh := sn.duplicate()
	sh.bg_color = Color(0.22, 0.30, 0.46, 0.96)
	sh.border_color = Color(1.0, 0.88, 0.45, 0.95)
	btn.add_theme_stylebox_override("normal", sn)
	btn.add_theme_stylebox_override("hover", sh)
	btn.add_theme_stylebox_override("pressed", sh)
	return btn


func _build_ui() -> void:
	var bg := ColorRect.new()
	bg.name = "LogDimBg"
	bg.color = Color(0.03, 0.04, 0.08, 0.92)
	bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(bg)
	bg.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_top_bar = ColorRect.new()
	_top_bar.position = Vector2(0.0, 0.0)
	_top_bar.size = Vector2(1024.0, 46.0)
	_top_bar.color = Color(0.07, 0.10, 0.17, 0.96)
	_top_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_top_bar)
	var top := _top_bar

	_title_lbl = Label.new()
	var title := _title_lbl
	title.text = "BACKLOG / 对白履历"
	title.position = Vector2(22.0, 8.0)
	title.size = Vector2(300.0, 30.0)
	title.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		title.add_theme_font_override("font", _font)
	title.add_theme_font_size_override("font_size", 21)
	title.add_theme_color_override("font_color", Color(1.0, 0.94, 0.76, 1.0))
	top.add_child(title)

	_info_label = Label.new()
	_info_label.position = Vector2(360.0, 12.0)
	_info_label.size = Vector2(460.0, 24.0)
	_info_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_info_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_info_label.add_theme_font_override("font", _font)
	_info_label.add_theme_font_size_override("font_size", 14)
	_info_label.add_theme_color_override("font_color", Color(0.76, 0.84, 0.96, 0.92))
	top.add_child(_info_label)

	_close_btn = _make_btn("LogCloseBtn", "返回剧情 (×)", 14)
	_close_btn.position = Vector2(856.0, 7.0)
	_close_btn.size = Vector2(146.0, 32.0)
	_close_btn.gui_input.connect(_on_close_btn_gui_input)
	top.add_child(_close_btn)

	# 固定 6 行虚拟化履历池（严禁按履历总数 add_child）
	for i in range(VISIBLE_ROWS):
		var row_panel := Panel.new()
		row_panel.name = "LogRow_%d" % i
		row_panel.position = Vector2(24.0, 56.0 + float(i) * 84.0)
		row_panel.size = Vector2(906.0, 78.0)
		row_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var sb := StyleBoxFlat.new()
		sb.bg_color = Color(0.09, 0.12, 0.19, 0.88)
		sb.border_color = Color(0.45, 0.54, 0.72, 0.45)
		sb.set_border_width_all(1)
		sb.set_corner_radius_all(5)
		row_panel.add_theme_stylebox_override("panel", sb)
		add_child(row_panel)

		var speaker_lbl := Label.new()
		speaker_lbl.position = Vector2(14.0, 6.0)
		speaker_lbl.size = Vector2(154.0, 26.0)
		speaker_lbl.clip_text = true
		speaker_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			speaker_lbl.add_theme_font_override("font", _font)
		speaker_lbl.add_theme_font_size_override("font_size", 16)
		speaker_lbl.add_theme_color_override("font_color", Color(1.0, 0.90, 0.58, 1.0))
		row_panel.add_child(speaker_lbl)

		var voice_btn := _make_btn("LogVoiceBtn_%d" % i, "▶ 语音", 12)
		voice_btn.position = Vector2(14.0, 40.0)
		voice_btn.size = Vector2(78.0, 28.0)
		voice_btn.visible = false
		voice_btn.gui_input.connect(_on_replay_voice_gui_input.bind(i))
		row_panel.add_child(voice_btn)

		var body_lbl := Label.new()
		body_lbl.position = Vector2(178.0, 8.0)
		body_lbl.size = Vector2(714.0, 64.0)
		body_lbl.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
		body_lbl.clip_text = true
		body_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			body_lbl.add_theme_font_override("font", _font)
		body_lbl.add_theme_font_size_override("font_size", 16)
		body_lbl.add_theme_color_override("font_color", Color(0.96, 0.97, 1.0, 1.0))
		row_panel.add_child(body_lbl)

		_rows.append({
			"panel": row_panel,
			"speaker": speaker_lbl,
			"voice_btn": voice_btn,
			"body": body_lbl,
			"voice_name": "",
			"voice_channel": 0,
		})

	# 右侧滚动条 + 顶 / 上 / 下 / 底 按钮
	var btn_top := _make_btn("LogScrollTopBtn", "顶", 13)
	btn_top.position = Vector2(944.0, 56.0)
	btn_top.size = Vector2(58.0, 34.0)
	btn_top.gui_input.connect(_on_scroll_btn_gui_input.bind("top"))
	add_child(btn_top)
	_scroll_btns["top"] = btn_top

	var btn_up := _make_btn("LogScrollUpBtn", "▲", 13)
	btn_up.position = Vector2(944.0, 96.0)
	btn_up.size = Vector2(58.0, 34.0)
	btn_up.gui_input.connect(_on_scroll_btn_gui_input.bind("up"))
	add_child(btn_up)
	_scroll_btns["up"] = btn_up

	_slider = VSlider.new()
	_slider.name = "LogScrollSlider"
	_slider.position = Vector2(958.0, 138.0)
	_slider.size = Vector2(30.0, 338.0)
	_slider.min_value = 0.0
	_slider.max_value = 1.0
	_slider.step = 1.0
	_slider.mouse_filter = Control.MOUSE_FILTER_STOP
	_slider.focus_mode = Control.FOCUS_NONE
	_slider.value_changed.connect(_on_slider_changed)
	add_child(_slider)

	var btn_down := _make_btn("LogScrollDownBtn", "▼", 13)
	btn_down.position = Vector2(944.0, 482.0)
	btn_down.size = Vector2(58.0, 34.0)
	btn_down.gui_input.connect(_on_scroll_btn_gui_input.bind("down"))
	add_child(btn_down)
	_scroll_btns["down"] = btn_down

	var btn_bot := _make_btn("LogScrollBottomBtn", "底", 13)
	btn_bot.position = Vector2(944.0, 522.0)
	btn_bot.size = Vector2(58.0, 34.0)
	btn_bot.gui_input.connect(_on_scroll_btn_gui_input.bind("bottom"))
	add_child(btn_bot)
	_scroll_btns["bottom"] = btn_bot


func setup(runtime_node: Node, audio_mgr: Node, logical_w: int = 1024, _logical_h: int = 576) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_apply_layout_preset(logical_w >= 1280)


func _apply_layout_preset(use_720p: bool) -> void:
	_is_720p_layout = use_720p
	var p: Dictionary = LAYOUT_PRESET_720P if use_720p else LAYOUT_PRESET_576P
	if _top_bar != null:
		_top_bar.size = Vector2(float(p["w"]), float(p["top_h"]))
	if _title_lbl != null:
		_title_lbl.position = p["title_pos"]
		_title_lbl.size = p["title_sz"]
		_title_lbl.add_theme_font_size_override("font_size", int(p["title_font"]))
	if _info_label != null:
		_info_label.position = p["info_pos"]
		_info_label.size = p["info_sz"]
		_info_label.add_theme_font_size_override("font_size", int(p["info_font"]))
	if _close_btn != null:
		_close_btn.position = p["close_pos"]
		_close_btn.size = p["close_sz"]
		_close_btn.add_theme_font_size_override("font_size", int(p["close_font"]))
	var rx := float(p["row_x"])
	var ry0 := float(p["row_y0"])
	var rstep := float(p["row_step"])
	var rw := float(p["row_w"])
	var rh := float(p["row_h"])
	for i in range(_rows.size()):
		var r: Dictionary = _rows[i]
		(r["panel"] as Control).position = Vector2(rx, ry0 + float(i) * rstep)
		(r["panel"] as Control).size = Vector2(rw, rh)
		var sp: Label = r["speaker"]
		sp.position = p["sp_pos"]
		sp.size = p["sp_sz"]
		sp.add_theme_font_size_override("font_size", int(p["sp_font"]))
		var vb: Button = r["voice_btn"]
		vb.position = p["vbtn_pos"]
		vb.size = p["vbtn_sz"]
		var bd: Label = r["body"]
		bd.position = p["body_pos"]
		bd.size = p["body_sz"]
		bd.add_theme_font_size_override("font_size", int(p["body_font"]))
	var sx := float(p["scroll_x"])
	var sw := float(p["scroll_w"])
	var sbh := float(p["scroll_btn_h"])
	if _scroll_btns.has("top"):
		(_scroll_btns["top"] as Control).position = Vector2(sx, float(p["top_btn_y"]))
		(_scroll_btns["top"] as Control).size = Vector2(sw, sbh)
	if _scroll_btns.has("up"):
		(_scroll_btns["up"] as Control).position = Vector2(sx, float(p["up_btn_y"]))
		(_scroll_btns["up"] as Control).size = Vector2(sw, sbh)
	if _slider != null:
		_slider.position = p["slider_pos"]
		_slider.size = p["slider_sz"]
	if _scroll_btns.has("down"):
		(_scroll_btns["down"] as Control).position = Vector2(sx, float(p["down_btn_y"]))
		(_scroll_btns["down"] as Control).size = Vector2(sw, sbh)
	if _scroll_btns.has("bottom"):
		(_scroll_btns["bottom"] as Control).position = Vector2(sx, float(p["bot_btn_y"]))
		(_scroll_btns["bottom"] as Control).size = Vector2(sw, sbh)


func open_panel() -> void:
	_scroll_offset = 0
	visible = true
	refresh_rows()


func close_panel() -> void:
	visible = false
	if _audio_mgr != null and _audio_mgr.has_method("stop_log_voice"):
		_audio_mgr.call("stop_log_voice")


func refresh_rows() -> void:
	if _runtime == null:
		return
	var summary: Dictionary = _runtime.call("get_extra_summary")
	_total_entries = int(summary.get("backlog_total", 0))
	var max_off := maxi(0, _total_entries - VISIBLE_ROWS)
	_scroll_offset = clampi(_scroll_offset, 0, max_off)

	_syncing_slider = true
	_slider.min_value = 0.0
	_slider.max_value = float(maxi(max_off, 1))
	# VSlider 顶部值大（更早履历），底部值 0（最新履历）
	_slider.value = float(_scroll_offset)
	_slider.editable = max_off > 0
	_syncing_slider = false

	# get_backlog_page 返回从最新倒序切片，显示时反转为时间正序（最新在最下）
	var page_newest_first: Array = _runtime.call("get_backlog_page", _scroll_offset, VISIBLE_ROWS)
	var ordered: Array = []
	for idx in range(page_newest_first.size() - 1, -1, -1):
		ordered.append(page_newest_first[idx])

	_info_label.text = "共 %d 条履历（当前显示 %d 条，偏移 %d）" % [_total_entries, ordered.size(), _scroll_offset]

	for i in range(VISIBLE_ROWS):
		var r: Dictionary = _rows[i]
		var panel: Panel = r["panel"]
		if i < ordered.size() and ordered[i] is Dictionary:
			var item: Dictionary = ordered[i]
			panel.visible = true
			var sp := str(item.get("speaker", "")).strip_edges()
			(r["speaker"] as Label).text = sp if not sp.is_empty() else "（旁白）"
			(r["body"] as Label).text = str(item.get("plain_text", ""))
			var vname := str(item.get("voice_name", "")).strip_edges()
			r["voice_name"] = vname
			r["voice_channel"] = int(item.get("voice_channel", 0))
			(r["voice_btn"] as Button).visible = not vname.is_empty()
		else:
			panel.visible = false
			r["voice_name"] = ""
			(r["voice_btn"] as Button).visible = false


func _on_panel_gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.pressed:
			if mb.button_index == MOUSE_BUTTON_WHEEL_UP:
				_scroll_by(1)
				get_viewport().set_input_as_handled()
				return
			elif mb.button_index == MOUSE_BUTTON_WHEEL_DOWN:
				_scroll_by(-1)
				get_viewport().set_input_as_handled()
				return
			elif mb.button_index == MOUSE_BUTTON_RIGHT:
				get_viewport().set_input_as_handled()
				close_requested.emit()
				return
		get_viewport().set_input_as_handled()
	elif event is InputEventScreenTouch:
		get_viewport().set_input_as_handled()


func _scroll_by(delta_off: int) -> void:
	var max_off := maxi(0, _total_entries - VISIBLE_ROWS)
	_scroll_offset = clampi(_scroll_offset + delta_off, 0, max_off)
	refresh_rows()


func _on_scroll_btn_gui_input(event: InputEvent, dir: String) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	var max_off := maxi(0, _total_entries - VISIBLE_ROWS)
	match dir:
		"top":
			_scroll_offset = max_off
		"up":
			_scroll_offset = mini(_scroll_offset + 1, max_off)
		"down":
			_scroll_offset = maxi(_scroll_offset - 1, 0)
		"bottom":
			_scroll_offset = 0
	refresh_rows()


func _on_slider_changed(v: float) -> void:
	if _syncing_slider:
		return
	_scroll_offset = clampi(int(round(v)), 0, maxi(0, _total_entries - VISIBLE_ROWS))
	refresh_rows()


func _on_replay_voice_gui_input(event: InputEvent, row_idx: int) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	if row_idx < 0 or row_idx >= _rows.size():
		return
	var r: Dictionary = _rows[row_idx]
	var vname := str(r["voice_name"])
	if not vname.is_empty() and _audio_mgr != null and _audio_mgr.has_method("replay_log_voice"):
		_audio_mgr.call("replay_log_voice", vname, int(r["voice_channel"]))


func _on_close_btn_gui_input(event: InputEvent) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		close_requested.emit()


func find_first_voice_row_index() -> int:
	for i in range(_rows.size()):
		if (_rows[i]["panel"] as Control).visible and not str(_rows[i]["voice_name"]).is_empty():
			return i
	return -1


func trigger_voice_row(row_idx: int) -> bool:
	if row_idx < 0 or row_idx >= _rows.size():
		return false
	var r: Dictionary = _rows[row_idx]
	var vname := str(r["voice_name"])
	if vname.is_empty() or _audio_mgr == null:
		return false
	return bool(_audio_mgr.call("replay_log_voice", vname, int(r["voice_channel"])))


func get_debug_stats() -> Dictionary:
	return {
		"visible": visible,
		"total_entries": _total_entries,
		"scroll_offset": _scroll_offset,
		"row_pool_size": _rows.size(),
		"runtime_add_child_count": _runtime_add_child_count,
	}
