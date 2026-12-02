extends Control
class_name MetaSaveLoadPanel
## 11 页签 Save / Load 面板（固定 2×4 = 8 卡片复用，运行期严格 0 add_child）：
## 1. 支持 01..09 手动 72 槽 + QL (8槽) + Auto (8槽)，总计 11 页签；
## 2. 切页通过 Cs2Runtime.get_save_page(tab) 仅拉取当前页 8 条元数据与 192×108 JPEG 字节，覆写至 8 个固定 ImageTexture（空槽置 null）；
## 3. 关窗立刻清空全部 8 张纹理引用，平时跑剧情显存占 0B；
## 4. New 角标由 global_state.last_saved_slot 单点驱动，单删同步清标；All Delete 弹确认且绝不动 global_state；
## 5. 底栏含 All Delete / Back / Title / GameEnd，严格全屏 STOP 零穿透。

signal save_slot_requested(tab: String, slot_index: int, is_overwrite: bool)
signal load_slot_requested(tab: String, slot_index: int)
signal delete_slot_requested(tab: String, slot_index: int)
signal all_delete_requested
signal back_requested
signal title_requested
signal game_end_requested

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const MAX_TABS := 22
const VISIBLE_TAB_SLOTS := 12 # 单行最多展示 10 常规页 + QL + Auto，绝不溢屏
const NORMAL_TABS_PER_GROUP := 10
const CARDS_PER_PAGE := 8

# 独立 576p / 720p 排版配置（纯由 GameProfile 逻辑分辨率驱动，严禁退化 G1/G2 576p 排版）
const LAYOUT_PRESET_576P := {
	"w": 1024.0, "h": 576.0,
	"top_h": 44.0, "title_pos": Vector2(22.0, 6.0), "title_sz": Vector2(360.0, 32.0), "title_font": 22,
	"hint_pos": Vector2(400.0, 10.0), "hint_sz": Vector2(600.0, 26.0), "hint_font": 14,
	"tab_pos": Vector2(20.0, 52.0), "tab_sz": Vector2(984.0, 34.0), "tab_sep": 6, "group_w": 92.0, "tab_w": 64.0, "tab_w_grouped": 62.0, "tab_h": 32.0, "tab_font": 14,
	"grid_pos": Vector2(20.0, 96.0), "grid_sz": Vector2(984.0, 412.0),
	"card_w": 482.0, "card_h": 96.0, "gap_x": 20.0, "gap_y": 8.0,
	"thumb_pos": Vector2(6.0, 3.0), "thumb_sz": Vector2(160.0, 90.0),
	"text_x": 174.0, "header_w": 256.0, "body_w": 298.0, "header_y": 6.0, "chap_y": 28.0, "prev_y": 50.0, "prev_h": 40.0,
	"header_font": 13, "chap_font": 14, "prev_font": 12,
	"del_pos": Vector2(442.0, 5.0), "del_sz": Vector2(34.0, 24.0),
	"bot_y": 520.0, "bot_h": 56.0, "bot_btn_y": 10.0, "bot_btn_h": 36.0, "bot_font": 15,
	"all_del_x": 24.0, "all_del_w": 190.0, "back_x": 534.0, "title_x": 690.0, "end_x": 846.0, "nav_w": 140.0, "end_w": 154.0,
}
const LAYOUT_PRESET_720P := {
	"w": 1280.0, "h": 720.0,
	"top_h": 54.0, "title_pos": Vector2(28.0, 9.0), "title_sz": Vector2(420.0, 36.0), "title_font": 26,
	"hint_pos": Vector2(470.0, 14.0), "hint_sz": Vector2(782.0, 28.0), "hint_font": 16,
	"tab_pos": Vector2(24.0, 64.0), "tab_sz": Vector2(1232.0, 40.0), "tab_sep": 8, "group_w": 112.0, "tab_w": 84.0, "tab_w_grouped": 82.0, "tab_h": 38.0, "tab_font": 16,
	"grid_pos": Vector2(24.0, 114.0), "grid_sz": Vector2(1232.0, 528.0),
	"card_w": 604.0, "card_h": 123.0, "gap_x": 24.0, "gap_y": 12.0,
	"thumb_pos": Vector2(6.0, 3.0), "thumb_sz": Vector2(208.0, 117.0),
	"text_x": 226.0, "header_w": 324.0, "body_w": 366.0, "header_y": 8.0, "chap_y": 36.0, "prev_y": 66.0, "prev_h": 50.0,
	"header_font": 15, "chap_font": 17, "prev_font": 14,
	"del_pos": Vector2(556.0, 7.0), "del_sz": Vector2(40.0, 28.0),
	"bot_y": 652.0, "bot_h": 68.0, "bot_btn_y": 12.0, "bot_btn_h": 44.0, "bot_font": 17,
	"all_del_x": 28.0, "all_del_w": 226.0, "back_x": 706.0, "title_x": 888.0, "end_x": 1070.0, "nav_w": 168.0, "end_w": 182.0,
}

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _is_720p_layout: bool = false

var _mode: String = "save" # "save" | "load"
var _from_title: bool = false
var _current_tab: String = "01"
var _tabs: PackedStringArray = PackedStringArray()
var _normal_tabs: PackedStringArray = PackedStringArray()
var _special_tabs: PackedStringArray = PackedStringArray()
var _use_tab_groups: bool = false
var _page_group: int = 0 # 0: 01~10, 1: 11~20
var _visible_tab_names: PackedStringArray = PackedStringArray()
var _current_page_items: Array = []

var _top_bar: ColorRect = null
var _tab_bar: HBoxContainer = null
var _cards_grid: Control = null
var _bottom_bar: ColorRect = null
var _title_label: Label = null
var _hint_label: Label = null
var _page_group_btn: Button = null
var _tab_buttons: Array[Button] = []
var _cards: Array[Dictionary] = []
var _btn_all_delete: Button = null
var _btn_back: Button = null
var _btn_title: Button = null
var _btn_game_end: Button = null
var _runtime_add_child_count: int = 0
var _built: bool = false


func _ready() -> void:
	name = "SaveLoadPanel"
	mouse_filter = Control.MOUSE_FILTER_STOP
	visible = false
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	gui_input.connect(_on_blocker_gui_input)
	_font = load(FONT_PATH)
	_build_ui()
	_built = true


func _on_blocker_gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.pressed and mb.button_index == MOUSE_BUTTON_RIGHT:
			get_viewport().set_input_as_handled()
			back_requested.emit()
			return
		get_viewport().set_input_as_handled()
	elif event is InputEventScreenTouch:
		get_viewport().set_input_as_handled()


func _make_font_btn(bname: String, txt: String, font_sz: int = 15) -> Button:
	var btn := Button.new()
	btn.name = bname
	btn.text = txt
	btn.mouse_filter = Control.MOUSE_FILTER_STOP
	btn.focus_mode = Control.FOCUS_NONE
	if _font != null:
		btn.add_theme_font_override("font", _font)
	btn.add_theme_font_size_override("font_size", font_sz)
	btn.add_theme_color_override("font_color", Color(0.95, 0.97, 1.0, 1.0))
	btn.add_theme_color_override("font_hover_color", Color(1.0, 0.90, 0.45, 1.0))
	btn.add_theme_color_override("font_disabled_color", Color(0.50, 0.54, 0.60, 0.70))
	_style_btn(btn, false)
	return btn


func _style_btn(btn: Button, active: bool) -> void:
	var sn := StyleBoxFlat.new()
	sn.bg_color = Color(0.24, 0.42, 0.68, 0.96) if active else Color(0.11, 0.14, 0.22, 0.90)
	sn.border_color = Color(1.0, 0.88, 0.45, 0.95) if active else Color(0.58, 0.66, 0.80, 0.60)
	sn.set_border_width_all(1)
	sn.set_corner_radius_all(4)
	var sh := sn.duplicate()
	sh.bg_color = Color(0.30, 0.48, 0.74, 0.98) if active else Color(0.20, 0.27, 0.42, 0.95)
	sh.border_color = Color(1.0, 0.90, 0.50, 0.95)
	btn.add_theme_stylebox_override("normal", sn)
	btn.add_theme_stylebox_override("hover", sh)
	btn.add_theme_stylebox_override("pressed", sh)


func _build_ui() -> void:
	var bg := ColorRect.new()
	bg.name = "DimBg"
	bg.color = Color(0.04, 0.05, 0.09, 0.96)
	bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(bg)
	bg.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	# 顶部标题栏
	_top_bar = ColorRect.new()
	_top_bar.name = "TopBar"
	_top_bar.position = Vector2(0.0, 0.0)
	_top_bar.size = Vector2(1024.0, 44.0)
	_top_bar.color = Color(0.08, 0.11, 0.18, 0.96)
	_top_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_top_bar)
	var top_bar := _top_bar

	_title_label = Label.new()
	_title_label.name = "ModeTitle"
	_title_label.position = Vector2(22.0, 6.0)
	_title_label.size = Vector2(360.0, 32.0)
	_title_label.text = "SAVE / 存档"
	_title_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_title_label.add_theme_font_override("font", _font)
	_title_label.add_theme_font_size_override("font_size", 22)
	_title_label.add_theme_color_override("font_color", Color(0.98, 0.95, 0.82, 1.0))
	top_bar.add_child(_title_label)

	_hint_label = Label.new()
	_hint_label.name = "HintLabel"
	_hint_label.position = Vector2(400.0, 10.0)
	_hint_label.size = Vector2(600.0, 26.0)
	_hint_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_hint_label.text = "请选择存档槽位"
	_hint_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_hint_label.add_theme_font_override("font", _font)
	_hint_label.add_theme_font_size_override("font_size", 14)
	_hint_label.add_theme_color_override("font_color", Color(0.76, 0.84, 0.96, 0.95))
	top_bar.add_child(_hint_label)

	# 页签栏（预分配 1 个切页组按钮 + 12 个固定页签槽：G1 显示 11 槽，G2/G3 启用 01~10 / 11~20 切页组 + QL + Auto，绝不溢屏）
	_tab_bar = HBoxContainer.new()
	_tab_bar.name = "TabBar"
	_tab_bar.position = Vector2(20.0, 52.0)
	_tab_bar.size = Vector2(984.0, 34.0)
	_tab_bar.add_theme_constant_override("separation", 6)
	_tab_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_tab_bar)
	var tab_bar := _tab_bar

	_page_group_btn = _make_font_btn("SavePageGroupBtn", "01~10 ⇄", 13)
	_page_group_btn.custom_minimum_size = Vector2(92.0, 32.0)
	_page_group_btn.visible = false
	_page_group_btn.gui_input.connect(_on_page_group_gui_input)
	tab_bar.add_child(_page_group_btn)

	for i in range(VISIBLE_TAB_SLOTS):
		var tb := _make_font_btn("SaveTab_%d" % i, "", 14)
		tb.custom_minimum_size = Vector2(64.0, 32.0)
		tb.visible = false
		tb.gui_input.connect(_on_tab_gui_input.bind(i))
		tab_bar.add_child(tb)
		_tab_buttons.append(tb)

	# 固定 2×4 = 8 张存档卡片网格（严禁实例化 88 张，切页复用）
	_cards_grid = Control.new()
	_cards_grid.name = "CardsGrid"
	_cards_grid.position = Vector2(20.0, 96.0)
	_cards_grid.size = Vector2(984.0, 412.0)
	_cards_grid.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_cards_grid)
	var grid := _cards_grid

	var card_w := 482.0
	var card_h := 96.0
	var gap_x := 20.0
	var gap_y := 8.0

	for i in range(CARDS_PER_PAGE):
		var col := i % 2
		var row := int(i / 2)
		var card := Panel.new()
		card.name = "SaveCard_%d" % i
		card.position = Vector2(float(col) * (card_w + gap_x), float(row) * (card_h + gap_y))
		card.size = Vector2(card_w, card_h)
		card.mouse_filter = Control.MOUSE_FILTER_STOP
		var sb := StyleBoxFlat.new()
		sb.bg_color = Color(0.10, 0.13, 0.20, 0.92)
		sb.border_color = Color(0.55, 0.64, 0.80, 0.65)
		sb.set_border_width_all(1)
		sb.set_corner_radius_all(5)
		card.add_theme_stylebox_override("panel", sb)
		card.gui_input.connect(_on_card_gui_input.bind(i))
		grid.add_child(card)

		# 左侧 160x90 缩略图（源字节为 192x108 JPEG，关窗置 null）
		var thumb_bg := ColorRect.new()
		thumb_bg.position = Vector2(6.0, 3.0)
		thumb_bg.size = Vector2(160.0, 90.0)
		thumb_bg.color = Color(0.04, 0.05, 0.08, 1.0)
		thumb_bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
		card.add_child(thumb_bg)

		var thumb_rect := TextureRect.new()
		thumb_rect.name = "Thumb_%d" % i
		thumb_rect.position = Vector2(6.0, 3.0)
		thumb_rect.size = Vector2(160.0, 90.0)
		thumb_rect.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		thumb_rect.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_COVERED
		thumb_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
		card.add_child(thumb_rect)

		var no_data_lbl := Label.new()
		no_data_lbl.position = Vector2(6.0, 3.0)
		no_data_lbl.size = Vector2(160.0, 90.0)
		no_data_lbl.text = "NO DATA"
		no_data_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		no_data_lbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		no_data_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			no_data_lbl.add_theme_font_override("font", _font)
		no_data_lbl.add_theme_font_size_override("font_size", 14)
		no_data_lbl.add_theme_color_override("font_color", Color(0.45, 0.50, 0.62, 0.85))
		card.add_child(no_data_lbl)

		# New 角标（由 global_state.last_saved_slot 单点驱动）
		var new_badge := Label.new()
		new_badge.name = "NewBadge_%d" % i
		new_badge.position = Vector2(10.0, 6.0)
		new_badge.size = Vector2(46.0, 20.0)
		new_badge.text = "NEW"
		new_badge.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		new_badge.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		new_badge.visible = false
		new_badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			new_badge.add_theme_font_override("font", _font)
		new_badge.add_theme_font_size_override("font_size", 12)
		new_badge.add_theme_color_override("font_color", Color(1.0, 0.94, 0.35, 1.0))
		new_badge.add_theme_color_override("font_outline_color", Color(0.65, 0.12, 0.08, 1.0))
		new_badge.add_theme_constant_override("outline_size", 3)
		card.add_child(new_badge)

		# 右侧元信息：编号 + 时间 + 章节 + 对白预览
		var header_lbl := Label.new()
		header_lbl.position = Vector2(174.0, 6.0)
		header_lbl.size = Vector2(256.0, 22.0)
		header_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			header_lbl.add_theme_font_override("font", _font)
		header_lbl.add_theme_font_size_override("font_size", 13)
		header_lbl.add_theme_color_override("font_color", Color(0.76, 0.86, 1.0, 1.0))
		card.add_child(header_lbl)

		var chapter_lbl := Label.new()
		chapter_lbl.position = Vector2(174.0, 28.0)
		chapter_lbl.size = Vector2(298.0, 22.0)
		chapter_lbl.clip_text = true
		chapter_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			chapter_lbl.add_theme_font_override("font", _font)
		chapter_lbl.add_theme_font_size_override("font_size", 14)
		chapter_lbl.add_theme_color_override("font_color", Color(1.0, 0.95, 0.78, 1.0))
		card.add_child(chapter_lbl)

		var preview_lbl := Label.new()
		preview_lbl.position = Vector2(174.0, 50.0)
		preview_lbl.size = Vector2(298.0, 40.0)
		preview_lbl.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
		preview_lbl.clip_text = true
		preview_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			preview_lbl.add_theme_font_override("font", _font)
		preview_lbl.add_theme_font_size_override("font_size", 12)
		preview_lbl.add_theme_color_override("font_color", Color(0.88, 0.90, 0.95, 0.95))
		card.add_child(preview_lbl)

		# 单删按钮 ×
		var del_btn := _make_font_btn("DelSlotBtn_%d" % i, "删", 12)
		del_btn.position = Vector2(442.0, 5.0)
		del_btn.size = Vector2(34.0, 24.0)
		del_btn.visible = false
		del_btn.gui_input.connect(_on_delete_slot_gui_input.bind(i))
		card.add_child(del_btn)

		_cards.append({
			"panel": card,
			"thumb_bg": thumb_bg,
			"thumb_rect": thumb_rect,
			"no_data": no_data_lbl,
			"new_badge": new_badge,
			"header": header_lbl,
			"chapter": chapter_lbl,
			"preview": preview_lbl,
			"del_btn": del_btn,
			"exists": false,
		})

	# 底栏：All Delete / Back / Title / GameEnd
	_bottom_bar = ColorRect.new()
	_bottom_bar.name = "BottomBar"
	_bottom_bar.position = Vector2(0.0, 520.0)
	_bottom_bar.size = Vector2(1024.0, 56.0)
	_bottom_bar.color = Color(0.07, 0.09, 0.15, 0.96)
	_bottom_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_bottom_bar)
	var bottom := _bottom_bar

	_btn_all_delete = _make_font_btn("AllDeleteBtn", "All Delete (清空存档)", 15)
	_btn_all_delete.position = Vector2(24.0, 10.0)
	_btn_all_delete.size = Vector2(190.0, 36.0)
	_btn_all_delete.gui_input.connect(_on_bottom_btn_gui_input.bind("all_delete"))
	bottom.add_child(_btn_all_delete)

	_btn_back = _make_font_btn("SaveLoadBackBtn", "Back / 返回", 15)
	_btn_back.position = Vector2(534.0, 10.0)
	_btn_back.size = Vector2(140.0, 36.0)
	_btn_back.gui_input.connect(_on_bottom_btn_gui_input.bind("back"))
	bottom.add_child(_btn_back)

	_btn_title = _make_font_btn("SaveLoadTitleBtn", "Title / 标题", 15)
	_btn_title.position = Vector2(690.0, 10.0)
	_btn_title.size = Vector2(140.0, 36.0)
	_btn_title.gui_input.connect(_on_bottom_btn_gui_input.bind("title"))
	bottom.add_child(_btn_title)

	_btn_game_end = _make_font_btn("SaveLoadGameEndBtn", "GameEnd / 退出", 15)
	_btn_game_end.position = Vector2(846.0, 10.0)
	_btn_game_end.size = Vector2(154.0, 36.0)
	_btn_game_end.gui_input.connect(_on_bottom_btn_gui_input.bind("game_end"))
	bottom.add_child(_btn_game_end)


func setup(runtime_node: Node, audio_mgr: Node, logical_w: int = 1024, _logical_h: int = 576) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_apply_layout_preset(logical_w >= 1280)
	if _runtime != null and _runtime.has_method("get_save_tabs"):
		_tabs = _runtime.call("get_save_tabs")
	else:
		_tabs = PackedStringArray(["01", "02", "03", "04", "05", "06", "07", "08", "09", "QL", "Auto"])
	_normal_tabs = PackedStringArray()
	_special_tabs = PackedStringArray()
	for t in _tabs:
		var ts := str(t)
		if ts == "QL" or ts == "Auto":
			_special_tabs.append(ts)
		else:
			_normal_tabs.append(ts)
	_use_tab_groups = _tabs.size() > VISIBLE_TAB_SLOTS
	_page_group = 0
	_refresh_tab_bar_slots()


func _apply_layout_preset(use_720p: bool) -> void:
	_is_720p_layout = use_720p
	var p: Dictionary = LAYOUT_PRESET_720P if use_720p else LAYOUT_PRESET_576P
	var w: float = float(p["w"])
	if _top_bar != null:
		_top_bar.size = Vector2(w, float(p["top_h"]))
	if _title_label != null:
		_title_label.position = p["title_pos"]
		_title_label.size = p["title_sz"]
		_title_label.add_theme_font_size_override("font_size", int(p["title_font"]))
	if _hint_label != null:
		_hint_label.position = p["hint_pos"]
		_hint_label.size = p["hint_sz"]
		_hint_label.add_theme_font_size_override("font_size", int(p["hint_font"]))
	if _tab_bar != null:
		_tab_bar.position = p["tab_pos"]
		_tab_bar.size = p["tab_sz"]
		_tab_bar.add_theme_constant_override("separation", int(p["tab_sep"]))
	if _page_group_btn != null:
		_page_group_btn.custom_minimum_size = Vector2(float(p["group_w"]), float(p["tab_h"]))
		_page_group_btn.add_theme_font_size_override("font_size", int(p["tab_font"]) - 1)
	for tb in _tab_buttons:
		tb.add_theme_font_size_override("font_size", int(p["tab_font"]))
	if _cards_grid != null:
		_cards_grid.position = p["grid_pos"]
		_cards_grid.size = p["grid_sz"]
	var card_w := float(p["card_w"])
	var card_h := float(p["card_h"])
	var gap_x := float(p["gap_x"])
	var gap_y := float(p["gap_y"])
	var thumb_pos: Vector2 = p["thumb_pos"]
	var thumb_sz: Vector2 = p["thumb_sz"]
	var tx := float(p["text_x"])
	for i in range(_cards.size()):
		var col := i % 2
		var row := int(i / 2)
		var c: Dictionary = _cards[i]
		(c["panel"] as Control).position = Vector2(float(col) * (card_w + gap_x), float(row) * (card_h + gap_y))
		(c["panel"] as Control).size = Vector2(card_w, card_h)
		(c["thumb_bg"] as Control).position = thumb_pos
		(c["thumb_bg"] as Control).size = thumb_sz
		(c["thumb_rect"] as Control).position = thumb_pos
		(c["thumb_rect"] as Control).size = thumb_sz
		(c["no_data"] as Control).position = thumb_pos
		(c["no_data"] as Control).size = thumb_sz
		var h_lbl: Label = c["header"]
		h_lbl.position = Vector2(tx, float(p["header_y"]))
		h_lbl.size = Vector2(float(p["header_w"]), 26.0 if use_720p else 22.0)
		h_lbl.add_theme_font_size_override("font_size", int(p["header_font"]))
		var ch_lbl: Label = c["chapter"]
		ch_lbl.position = Vector2(tx, float(p["chap_y"]))
		ch_lbl.size = Vector2(float(p["body_w"]), 26.0 if use_720p else 22.0)
		ch_lbl.add_theme_font_size_override("font_size", int(p["chap_font"]))
		var pr_lbl: Label = c["preview"]
		pr_lbl.position = Vector2(tx, float(p["prev_y"]))
		pr_lbl.size = Vector2(float(p["body_w"]), float(p["prev_h"]))
		pr_lbl.add_theme_font_size_override("font_size", int(p["prev_font"]))
		var d_btn: Button = c["del_btn"]
		d_btn.position = p["del_pos"]
		d_btn.size = p["del_sz"]
	if _bottom_bar != null:
		_bottom_bar.position = Vector2(0.0, float(p["bot_y"]))
		_bottom_bar.size = Vector2(w, float(p["bot_h"]))
	var by := float(p["bot_btn_y"])
	var bh := float(p["bot_btn_h"])
	var bfont := int(p["bot_font"])
	if _btn_all_delete != null:
		_btn_all_delete.position = Vector2(float(p["all_del_x"]), by)
		_btn_all_delete.size = Vector2(float(p["all_del_w"]), bh)
		_btn_all_delete.add_theme_font_size_override("font_size", bfont)
	if _btn_back != null:
		_btn_back.position = Vector2(float(p["back_x"]), by)
		_btn_back.size = Vector2(float(p["nav_w"]), bh)
		_btn_back.add_theme_font_size_override("font_size", bfont)
	if _btn_title != null:
		_btn_title.position = Vector2(float(p["title_x"]), by)
		_btn_title.size = Vector2(float(p["nav_w"]), bh)
		_btn_title.add_theme_font_size_override("font_size", bfont)
	if _btn_game_end != null:
		_btn_game_end.position = Vector2(float(p["end_x"]), by)
		_btn_game_end.size = Vector2(float(p["end_w"]), bh)
		_btn_game_end.add_theme_font_size_override("font_size", bfont)


func _refresh_tab_bar_slots() -> void:
	_visible_tab_names = PackedStringArray()
	if _use_tab_groups:
		var total_groups := maxi(1, int(ceil(float(_normal_tabs.size()) / float(NORMAL_TABS_PER_GROUP))))
		_page_group = clampi(_page_group, 0, total_groups - 1)
		var g_start := _page_group * NORMAL_TABS_PER_GROUP
		var g_end := mini(g_start + NORMAL_TABS_PER_GROUP, _normal_tabs.size())
		if _page_group_btn != null:
			_page_group_btn.visible = true
			var first_lbl := str(_normal_tabs[g_start]) if g_start < _normal_tabs.size() else "01"
			var last_lbl := str(_normal_tabs[g_end - 1]) if g_end > g_start else "10"
			_page_group_btn.text = "%s~%s ⇄" % [first_lbl, last_lbl]
			_style_btn(_page_group_btn, _page_group > 0)
		for i in range(g_start, g_end):
			_visible_tab_names.append(_normal_tabs[i])
		for st in _special_tabs:
			_visible_tab_names.append(st)
	else:
		if _page_group_btn != null:
			_page_group_btn.visible = false
		for t in _tabs:
			_visible_tab_names.append(t)

	var p: Dictionary = LAYOUT_PRESET_720P if _is_720p_layout else LAYOUT_PRESET_576P
	var btn_w := float(p["tab_w"]) if not _use_tab_groups else float(p["tab_w_grouped"])
	var btn_h := float(p["tab_h"])
	for i in range(_tab_buttons.size()):
		if i < _visible_tab_names.size():
			_tab_buttons[i].text = str(_visible_tab_names[i])
			_tab_buttons[i].custom_minimum_size = Vector2(btn_w, btn_h)
			_tab_buttons[i].visible = true
		else:
			_tab_buttons[i].visible = false


func _sync_group_for_tab(tab_name: String) -> void:
	if not _use_tab_groups:
		return
	for i in range(_normal_tabs.size()):
		if str(_normal_tabs[i]) == tab_name:
			_page_group = int(i / NORMAL_TABS_PER_GROUP)
			return


func open_panel(mode: String, from_title: bool = false, initial_tab: String = "") -> void:
	_mode = "load" if mode == "load" else "save"
	_from_title = from_title
	if not initial_tab.is_empty():
		_current_tab = initial_tab
	elif _current_tab.is_empty():
		_current_tab = "01"
	if _mode == "save" and (_current_tab == "QL" or _current_tab == "Auto"):
		_current_tab = "01"
	_sync_group_for_tab(_current_tab)

	var first_norm := str(_normal_tabs[0]) if not _normal_tabs.is_empty() else "01"
	var last_norm := str(_normal_tabs[_normal_tabs.size() - 1]) if not _normal_tabs.is_empty() else "09"
	var total_slots := _tabs.size() * CARDS_PER_PAGE
	_title_label.text = "SAVE / 存档" if _mode == "save" else "LOAD / 读档"
	_hint_label.text = (
		"点击任意 %s~%s 槽位保存进度（共 %d 槽，QL/Auto 仅供读取）" % [first_norm, last_norm, total_slots]
		if _mode == "save"
		else "点击已有存档读取进度（共 %d 页签 / %d 槽）" % [_tabs.size(), total_slots]
	)
	_btn_title.visible = not from_title
	visible = true
	refresh_current_page()


func close_panel() -> void:
	visible = false
	release_all_card_textures()


## 关窗立刻释放全部 8 张卡片纹理，确保跑剧情期间显存占 0B。
func release_all_card_textures() -> void:
	for c in _cards:
		var tr: TextureRect = c["thumb_rect"]
		tr.texture = null


func select_tab(tab_name: String) -> void:
	_current_tab = tab_name
	_sync_group_for_tab(tab_name)
	refresh_current_page()


func toggle_page_group() -> void:
	if not _use_tab_groups:
		return
	var total_groups := maxi(1, int(ceil(float(_normal_tabs.size()) / float(NORMAL_TABS_PER_GROUP))))
	_page_group = (_page_group + 1) % total_groups
	var first_idx := _page_group * NORMAL_TABS_PER_GROUP
	if first_idx < _normal_tabs.size():
		_current_tab = str(_normal_tabs[first_idx])
	refresh_current_page()


func refresh_current_page() -> void:
	if _runtime == null:
		return
	_refresh_tab_bar_slots()
	for i in range(mini(_visible_tab_names.size(), _tab_buttons.size())):
		var tname := str(_visible_tab_names[i])
		var active := tname == _current_tab
		_style_btn(_tab_buttons[i], active)
		# Save 模式下 QL / Auto 页签仅可查看与删除，不可手动覆写
		_tab_buttons[i].disabled = false

	release_all_card_textures()
	_current_page_items = _runtime.call("get_save_page", _current_tab)

	for i in range(CARDS_PER_PAGE):
		var c: Dictionary = _cards[i]
		var tr: TextureRect = c["thumb_rect"]
		var no_data: Label = c["no_data"]
		var new_badge: Label = c["new_badge"]
		var header: Label = c["header"]
		var chapter: Label = c["chapter"]
		var preview: Label = c["preview"]
		var del_btn: Button = c["del_btn"]

		if i >= _current_page_items.size():
			c["exists"] = false
			tr.texture = null
			no_data.visible = true
			new_badge.visible = false
			header.text = "%s-%02d" % [_current_tab, i + 1]
			chapter.text = ""
			preview.text = ""
			del_btn.visible = false
			continue

		var item: Dictionary = _current_page_items[i]
		var exists := bool(item.get("exists", false))
		c["exists"] = exists
		var slot_num := "%s-%02d" % [str(item.get("tab", _current_tab)), i + 1]

		if exists:
			no_data.visible = false
			new_badge.visible = bool(item.get("is_new", false))
			var ts := int(item.get("saved_at_unix", 0))
			var dt_str := _format_unix(ts)
			header.text = "%s   %s" % [slot_num, dt_str]
			var chap := str(item.get("chapter_title", "")).strip_edges()
			var sc := str(item.get("script_name", ""))
			chapter.text = chap if not chap.is_empty() else sc
			preview.text = str(item.get("preview_text", "")).replace("\n", " ")
			del_btn.visible = true

			var jpg: PackedByteArray = item.get("thumb_jpeg", PackedByteArray())
			if jpg.size() > 0:
				var img := Image.new()
				if img.load_jpg_from_buffer(jpg) == OK:
					tr.texture = ImageTexture.create_from_image(img)
				else:
					tr.texture = null
			else:
				tr.texture = null
		else:
			tr.texture = null
			no_data.visible = true
			new_badge.visible = false
			header.text = "%s   ----/--/-- --:--" % slot_num
			chapter.text = "（空槽位）"
			preview.text = ""
			del_btn.visible = false


func _format_unix(unix_sec: int) -> String:
	if unix_sec <= 0:
		return "----/--/-- --:--"
	var dt: Dictionary = Time.get_datetime_dict_from_unix_time(unix_sec)
	return "%04d/%02d/%02d %02d:%02d" % [
		int(dt.get("year", 2026)),
		int(dt.get("month", 1)),
		int(dt.get("day", 1)),
		int(dt.get("hour", 0)),
		int(dt.get("minute", 0)),
	]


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


func _on_page_group_gui_input(event: InputEvent) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		toggle_page_group()


func _on_tab_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if idx >= 0 and idx < _visible_tab_names.size():
			select_tab(str(_visible_tab_names[idx]))


func _on_card_gui_input(event: InputEvent, slot_idx: int) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	if slot_idx < 0 or slot_idx >= _cards.size():
		return
	var exists := bool(_cards[slot_idx]["exists"])
	if _mode == "save":
		if _current_tab == "QL" or _current_tab == "Auto":
			return
		save_slot_requested.emit(_current_tab, slot_idx, exists)
	else:
		if not exists:
			return
		load_slot_requested.emit(_current_tab, slot_idx)


func _on_delete_slot_gui_input(event: InputEvent, slot_idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if slot_idx >= 0 and slot_idx < _cards.size() and bool(_cards[slot_idx]["exists"]):
			delete_slot_requested.emit(_current_tab, slot_idx)


func _on_bottom_btn_gui_input(event: InputEvent, action: String) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	match action:
		"all_delete":
			all_delete_requested.emit()
		"back":
			back_requested.emit()
		"title":
			title_requested.emit()
		"game_end":
			game_end_requested.emit()


func get_debug_stats() -> Dictionary:
	var live_tex := 0
	for c in _cards:
		if (c["thumb_rect"] as TextureRect).texture != null:
			live_tex += 1
	return {
		"visible": visible,
		"mode": _mode,
		"tab": _current_tab,
		"tab_count": _tabs.size(),
		"page_group": _page_group,
		"use_tab_groups": _use_tab_groups,
		"card_pool_size": _cards.size(),
		"live_card_textures": live_tex,
		"is_720p_layout": _is_720p_layout,
		"runtime_add_child_count": _runtime_add_child_count,
	}


func get_card_global_rect(slot_idx: int) -> Rect2:
	if slot_idx >= 0 and slot_idx < _cards.size():
		return (_cards[slot_idx]["panel"] as Control).get_global_rect()
	return Rect2()


func get_tab_global_rect(tab_name: String) -> Rect2:
	for i in range(_visible_tab_names.size()):
		if str(_visible_tab_names[i]) == tab_name and i < _tab_buttons.size() and _tab_buttons[i].visible:
			return _tab_buttons[i].get_global_rect()
	return Rect2()


func get_page_group_btn_global_rect() -> Rect2:
	if _page_group_btn != null and _page_group_btn.visible:
		return _page_group_btn.get_global_rect()
	return Rect2()


func _exit_tree() -> void:
	release_all_card_textures()
