extends Control
class_name MetaConfigPanel
## 全局暗色半透明 Menu（7 入口）与完整 5 大设置页（全部预建固定节点，运行期严格 0 add_child）：
## 1. Menu 7 项：Save / Load / Sound / Text / Dialog / Shortcut(iOS手势) / System(原生触控设置) + 返回鉴赏(回想态)；
## 2. Sound 页：左侧 BGM/SE/VOICE/SYSVOICE 开关 + 10 格音量条 + 7 位角色头像 System Voice 切换器（独占 _sysvoice_player 防叠音）+ VOICE SKIP / MOVIE SKIP；
##    右侧 8 路核心角色独立音量滑块与试听（按 Rust Profile 动态绑定 #670..=695）；
## 3. Text 页：文字速度 / 快进速度 / 自动速度 / 对话框透明度（实时生效并落盘）；
## 4. Dialog 页：各类确认弹窗开关复选框持久化；
## 5. System 页：彻底替代失效 cs2conf.dll（切句中断语音 / 未读快进 / 跳过已读影片 / 全屏切换 / 独立「鉴赏全解锁预览」preview_unlock_all）；
## 6. Shortcut 页：iOS 触控手势与键鼠操作卡片说明。

signal open_save_requested
signal open_load_requested
signal return_to_extra_requested
signal return_to_dave_requested
signal preferences_changed
signal back_requested
signal title_requested
signal game_end_requested

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const MAX_SYSVOICE_CHARS := 12
const MAX_CHAR_VOL_ROWS := 12
const VOLUME_STEPS := 10

const G3_PROGRESS_CARD_TITLES := [
	"综合攻略达成率 (Overall)",
	"主线总进度 (Main)",
	"正篇 · Blanc Aile",
	"序章 · Prologue",
	"后日谈 · After",
	"戴夫冲冲频道 (Dave)",
	"场景回想完成率 (Scene)",
	"戴夫前戏与特辑收集",
]

const G2_PROGRESS_SPECS := [
	{"id": "yuj", "title": "任性之茧 (雄二过去篇)", "kind": "chapter", "var_idx": 710, "max_chapters": 15},
	{"id": "yum", "title": "榊由美子 After",         "kind": "chapter", "var_idx": 711, "max_chapters": 5},
	{"id": "ama", "title": "周防天音 After",         "kind": "chapter", "var_idx": 712, "max_chapters": 6},
	{"id": "mic", "title": "松嶋满 After",           "kind": "chapter", "var_idx": 713, "max_chapters": 6},
	{"id": "mak", "title": "入巢莳菜 After",         "kind": "chapter", "var_idx": 714, "max_chapters": 9},
	{"id": "sac", "title": "小岭幸 After",           "kind": "chapter", "var_idx": 715, "max_chapters": 6},
	{"id": "dav", "title": "戴夫教授的冲冲频道",     "kind": "dave_bits", "var_idx": 716, "max_count": 6},
	{"id": "sss", "title": "短篇集 (Short Stories)", "kind": "ss_bits", "var_idx_lo": 717, "var_idx_hi": 718, "max_count": 33},
]

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _is_720p_layout: bool = false

var _from_title: bool = false
var _recollection_mode: bool = false
var _dave_sandbox_mode: bool = false
var _has_progress_tab: bool = false
var _progress_mode: String = "none" # "none" | "g2_routes" | "g3_weighted"
var _active_page: String = "menu" # "menu" | "sound" | "text" | "dialog" | "progress" | "system" | "shortcut"

var _top_bar: ColorRect = null
var _nav_bar: HBoxContainer = null
var _body_root: Control = null
var _bottom_bar: ColorRect = null
var _title_label: Label = null
var _sub_label: Label = null
var _nav_buttons: Dictionary = {} # page_id -> Button
var _pages: Dictionary = {} # page_id -> Control
var _menu_card: Panel = null
var _sound_left_panel: Panel = null
var _sound_right_panel: Panel = null
var _text_card: Panel = null
var _dialog_card: Panel = null
var _system_card: Panel = null
var _shortcut_heading: Label = null
var _shortcut_cards: Array[Panel] = []

# Menu 入口
var _menu_buttons: Dictionary = {} # id -> Button
var _menu_return_extra_btn: Button = null
var _menu_heading_lbl: Label = null

# Sound 页控件
var _left_vol_rows: Dictionary = {} # key -> {toggle: Button, bars: Array[Button], val_lbl: Label}
var _sysvoice_char_btns: Array[Dictionary] = [] # [{btn, icon, lbl, char_id, sample_voice, tex_normal, tex_selected}]
var _voice_skip_btn: Button = null
var _movie_skip_btn: Button = null
var _char_vol_rows: Array[Dictionary] = [] # [{row, toggle, name_lbl, slider, val_lbl, test_btn, char_id, sample_voice}]

# Progress 页控件（第二部专属 $710..718，预建 8 张路线进度卡，0 add_child）
var _progress_summary_lbl: Label = null
var _progress_cards: Array[Dictionary] = [] # [{title_lbl, pct_lbl, detail_lbl, bar, badge_lbl}]

# Text 页控件
var _text_speed_slider: HSlider = null
var _text_speed_val: Label = null
var _skip_speed_slider: HSlider = null
var _skip_speed_val: Label = null
var _auto_wait_slider: HSlider = null
var _auto_wait_val: Label = null
var _opacity_slider: HSlider = null
var _opacity_val: Label = null
var _opacity_preview_panel: Panel = null

# Dialog 页复选框
var _dialog_checks: Dictionary = {} # pref_key -> CheckBox

# System 页原生触控开关
var _system_checks: Dictionary = {} # pref_key -> CheckBox
var _preview_unlock_status_lbl: Label = null

# 底栏按钮
var _btn_back: Button = null
var _btn_title: Button = null
var _btn_game_end: Button = null
var _syncing_ui: bool = false
var _runtime_add_child_count: int = 0


func _ready() -> void:
	name = "ConfigMenuPanel"
	mouse_filter = Control.MOUSE_FILTER_STOP
	visible = false
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	gui_input.connect(_on_blocker_gui_input)
	_font = load(FONT_PATH)
	_build_ui()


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


func _make_btn(bname: String, txt: String, font_sz: int = 15) -> Button:
	var btn := Button.new()
	btn.name = bname
	btn.text = txt
	btn.mouse_filter = Control.MOUSE_FILTER_STOP
	btn.focus_mode = Control.FOCUS_NONE
	if _font != null:
		btn.add_theme_font_override("font", _font)
	btn.add_theme_font_size_override("font_size", font_sz)
	btn.add_theme_color_override("font_color", Color(0.95, 0.97, 1.0, 1.0))
	btn.add_theme_color_override("font_hover_color", Color(1.0, 0.91, 0.45, 1.0))
	btn.add_theme_color_override("font_disabled_color", Color(0.45, 0.48, 0.55, 0.70))
	_style_btn(btn, false)
	return btn


func _style_btn(btn: Button, active: bool) -> void:
	var sn := StyleBoxFlat.new()
	sn.bg_color = Color(0.24, 0.42, 0.68, 0.96) if active else Color(0.11, 0.14, 0.22, 0.90)
	sn.border_color = Color(1.0, 0.88, 0.45, 0.95) if active else Color(0.56, 0.64, 0.78, 0.58)
	sn.set_border_width_all(1)
	sn.set_corner_radius_all(4)
	var sh := sn.duplicate()
	sh.bg_color = Color(0.30, 0.50, 0.78, 0.98) if active else Color(0.20, 0.28, 0.42, 0.95)
	sh.border_color = Color(1.0, 0.90, 0.48, 0.95)
	btn.add_theme_stylebox_override("normal", sn)
	btn.add_theme_stylebox_override("hover", sh)
	btn.add_theme_stylebox_override("pressed", sh)


func _make_label(txt: String, font_sz: int = 15, col: Color = Color(0.94, 0.96, 1.0, 1.0)) -> Label:
	var lbl := Label.new()
	lbl.text = txt
	lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		lbl.add_theme_font_override("font", _font)
	lbl.add_theme_font_size_override("font_size", font_sz)
	lbl.add_theme_color_override("font_color", col)
	return lbl


func _make_checkbox(cname: String, txt: String, font_sz: int = 16) -> CheckBox:
	var cb := CheckBox.new()
	cb.name = cname
	cb.text = "  " + txt
	cb.mouse_filter = Control.MOUSE_FILTER_STOP
	cb.focus_mode = Control.FOCUS_NONE
	if _font != null:
		cb.add_theme_font_override("font", _font)
	cb.add_theme_font_size_override("font_size", font_sz)
	cb.add_theme_color_override("font_color", Color(0.95, 0.97, 1.0, 1.0))
	cb.add_theme_color_override("font_hover_color", Color(1.0, 0.92, 0.50, 1.0))
	var sn := StyleBoxFlat.new()
	sn.bg_color = Color(0.12, 0.16, 0.24, 0.85)
	sn.border_color = Color(0.55, 0.65, 0.82, 0.55)
	sn.set_border_width_all(1)
	sn.set_corner_radius_all(5)
	sn.content_margin_left = 12
	sn.content_margin_right = 12
	var sp := sn.duplicate()
	sp.bg_color = Color(0.18, 0.28, 0.44, 0.92)
	sp.border_color = Color(1.0, 0.88, 0.45, 0.85)
	cb.add_theme_stylebox_override("normal", sn)
	cb.add_theme_stylebox_override("hover", sp)
	cb.add_theme_stylebox_override("pressed", sp)
	cb.add_theme_stylebox_override("hover_pressed", sp)
	return cb


func _build_ui() -> void:
	# 全屏暗色半透明幕布
	var bg := ColorRect.new()
	bg.name = "MenuDimBg"
	bg.color = Color(0.03, 0.04, 0.08, 0.90)
	bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(bg)
	bg.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	# 顶部导航栏
	_top_bar = ColorRect.new()
	var top_bar := _top_bar
	top_bar.name = "ConfigTopBar"
	top_bar.position = Vector2(0.0, 0.0)
	top_bar.size = Vector2(1024.0, 48.0)
	top_bar.color = Color(0.07, 0.10, 0.17, 0.96)
	top_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(top_bar)

	_title_label = _make_label("SYSTEM MENU / 系统菜单", 20, Color(1.0, 0.94, 0.76, 1.0))
	_title_label.position = Vector2(18.0, 10.0)
	_title_label.size = Vector2(260.0, 28.0)
	top_bar.add_child(_title_label)

	_nav_bar = HBoxContainer.new()
	var nav_bar := _nav_bar
	nav_bar.name = "ConfigNavBar"
	nav_bar.position = Vector2(280.0, 8.0)
	nav_bar.size = Vector2(732.0, 32.0)
	nav_bar.add_theme_constant_override("separation", 5)
	nav_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	top_bar.add_child(nav_bar)

	var nav_specs := [
		{"id": "menu", "label": "主菜单"},
		{"id": "sound", "label": "Sound 音频"},
		{"id": "text", "label": "Text 文字"},
		{"id": "dialog", "label": "Dialog 确认"},
		{"id": "progress", "label": "攻略进度"},
		{"id": "system", "label": "System 触控"},
		{"id": "shortcut", "label": "手势说明"},
	]
	for spec in nav_specs:
		var pid: String = str(spec["id"])
		var nb := _make_btn("NavBtn_%s" % pid, str(spec["label"]), 13)
		nb.custom_minimum_size = Vector2(96.0, 32.0)
		if pid == "progress":
			nb.visible = false
		nb.gui_input.connect(_on_nav_btn_gui_input.bind(pid))
		nav_bar.add_child(nb)
		_nav_buttons[pid] = nb

	# 中间内容容器
	_body_root = Control.new()
	var body := _body_root
	body.name = "ConfigBody"
	body.position = Vector2(0.0, 48.0)
	body.size = Vector2(1024.0, 472.0)
	body.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(body)

	_build_menu_page(body)
	_build_sound_page(body)
	_build_text_page(body)
	_build_dialog_page(body)
	_build_progress_page(body)
	_build_system_page(body)
	_build_shortcut_page(body)

	# 底栏：Back / Title / GameEnd
	_bottom_bar = ColorRect.new()
	var bottom := _bottom_bar
	bottom.name = "ConfigBottomBar"
	bottom.position = Vector2(0.0, 520.0)
	bottom.size = Vector2(1024.0, 56.0)
	bottom.color = Color(0.07, 0.09, 0.15, 0.96)
	bottom.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(bottom)

	_sub_label = _make_label("所有设置即时生效并原子落盘至 global_state.json", 13, Color(0.70, 0.78, 0.92, 0.92))
	_sub_label.position = Vector2(22.0, 18.0)
	_sub_label.size = Vector2(490.0, 22.0)
	bottom.add_child(_sub_label)

	_btn_back = _make_btn("ConfigBackBtn", "Back / 返回", 15)
	_btn_back.position = Vector2(534.0, 10.0)
	_btn_back.size = Vector2(140.0, 36.0)
	_btn_back.gui_input.connect(_on_bottom_btn_gui_input.bind("back"))
	bottom.add_child(_btn_back)

	_btn_title = _make_btn("ConfigTitleBtn", "Title / 标题", 15)
	_btn_title.position = Vector2(690.0, 10.0)
	_btn_title.size = Vector2(140.0, 36.0)
	_btn_title.gui_input.connect(_on_bottom_btn_gui_input.bind("title"))
	bottom.add_child(_btn_title)

	_btn_game_end = _make_btn("ConfigGameEndBtn", "GameEnd / 退出", 15)
	_btn_game_end.position = Vector2(846.0, 10.0)
	_btn_game_end.size = Vector2(154.0, 36.0)
	_btn_game_end.gui_input.connect(_on_bottom_btn_gui_input.bind("game_end"))
	bottom.add_child(_btn_game_end)


func _build_menu_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "Page_menu"
	page.size = parent.size
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["menu"] = page

	_menu_card = Panel.new()
	var card := _menu_card
	card.position = Vector2(212.0, 34.0)
	card.size = Vector2(600.0, 404.0)
	card.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.10, 0.17, 0.90)
	sb.border_color = Color(0.68, 0.76, 0.92, 0.65)
	sb.set_border_width_all(1)
	sb.set_corner_radius_all(8)
	card.add_theme_stylebox_override("panel", sb)
	page.add_child(card)

	_menu_heading_lbl = _make_label("快捷菜单（7 大入口）", 19, Color(1.0, 0.92, 0.68, 1.0))
	_menu_heading_lbl.position = Vector2(24.0, 16.0)
	_menu_heading_lbl.size = Vector2(552.0, 28.0)
	_menu_heading_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	card.add_child(_menu_heading_lbl)

	var items := [
		{"id": "save", "label": "Save / 存档", "col": 0, "row": 0},
		{"id": "load", "label": "Load / 读档", "col": 1, "row": 0},
		{"id": "sound", "label": "Sound / 音频与系统语音", "col": 0, "row": 1},
		{"id": "text", "label": "Text / 文字与速度", "col": 1, "row": 1},
		{"id": "dialog", "label": "Dialog / 确认弹窗", "col": 0, "row": 2},
		{"id": "shortcut", "label": "Shortcut / iOS 手势说明", "col": 1, "row": 2},
		{"id": "system", "label": "System / 原生触控设置", "col": 0, "row": 3},
		{"id": "progress", "label": "Progress / 攻略进度", "col": 1, "row": 3},
	]
	for item in items:
		var mid: String = str(item["id"])
		var btn := _make_btn("MenuEntry_%s" % mid, str(item["label"]), 16)
		var col := int(item["col"])
		var row := int(item["row"])
		btn.position = Vector2(36.0 + float(col) * 274.0, 62.0 + float(row) * 62.0)
		btn.size = Vector2(254.0, 48.0)
		if mid == "progress":
			btn.visible = false
		btn.gui_input.connect(_on_menu_entry_gui_input.bind(mid))
		card.add_child(btn)
		_menu_buttons[mid] = btn

	# 回想模式下醒目的「返回鉴赏」入口
	_menu_return_extra_btn = _make_btn("MenuReturnExtraBtn", "返回鉴赏 (退出回想)", 16)
	_menu_return_extra_btn.position = Vector2(173.0, 314.0)
	_menu_return_extra_btn.size = Vector2(254.0, 44.0)
	_style_btn(_menu_return_extra_btn, true)
	_menu_return_extra_btn.visible = false
	_menu_return_extra_btn.gui_input.connect(_on_menu_entry_gui_input.bind("return_extra"))
	card.add_child(_menu_return_extra_btn)

	var tip := _make_label("提示：剧情中点击右下角 Menu、按右键或 ESC 均可随时呼出此菜单", 13, Color(0.76, 0.82, 0.94, 0.88))
	tip.position = Vector2(24.0, 366.0)
	tip.size = Vector2(552.0, 26.0)
	tip.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	card.add_child(tip)


func _build_sound_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "Page_sound"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["sound"] = page

	# 左侧容器：BGM / SE / VOICE / SYSTEM VOICE 开关 + 10 格音量条 + 角色头像 + VOICE/MOVIE SKIP
	_sound_left_panel = Panel.new()
	var left_panel := _sound_left_panel
	left_panel.position = Vector2(18.0, 12.0)
	left_panel.size = Vector2(492.0, 448.0)
	left_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var lsb := StyleBoxFlat.new()
	lsb.bg_color = Color(0.08, 0.11, 0.17, 0.88)
	lsb.border_color = Color(0.50, 0.60, 0.78, 0.55)
	lsb.set_border_width_all(1)
	lsb.set_corner_radius_all(6)
	left_panel.add_theme_stylebox_override("panel", lsb)
	page.add_child(left_panel)

	var lt := _make_label("主通道音量与系统语音", 16, Color(1.0, 0.92, 0.68, 1.0))
	lt.position = Vector2(14.0, 10.0)
	lt.size = Vector2(464.0, 24.0)
	left_panel.add_child(lt)

	var ch_specs := [
		{"key": "bgm", "label": "BGM"},
		{"key": "se", "label": "SE"},
		{"key": "voice", "label": "VOICE"},
		{"key": "sysvoice", "label": "SYS VOICE"},
	]
	for r_idx in range(ch_specs.size()):
		var ck: String = str(ch_specs[r_idx]["key"])
		var y := 44.0 + float(r_idx) * 44.0
		var tbtn := _make_btn("SoundToggle_%s" % ck, "%s ON" % str(ch_specs[r_idx]["label"]), 12 if ck == "sysvoice" else 13)
		tbtn.position = Vector2(14.0, y)
		tbtn.size = Vector2(120.0, 32.0)
		tbtn.clip_text = true
		tbtn.gui_input.connect(_on_left_sound_toggle.bind(ck))
		left_panel.add_child(tbtn)

		var bars: Array[Button] = []
		for step in range(VOLUME_STEPS):
			var b := _make_btn("SoundBar_%s_%d" % [ck, step], "", 10)
			b.position = Vector2(142.0 + float(step) * 29.0, y + 3.0)
			b.size = Vector2(25.0, 26.0)
			b.gui_input.connect(_on_left_sound_step.bind(ck, step + 1))
			left_panel.add_child(b)
			bars.append(b)

		var vlbl := _make_label("100%", 13, Color(0.88, 0.94, 1.0, 1.0))
		vlbl.position = Vector2(436.0, y + 6.0)
		vlbl.size = Vector2(44.0, 22.0)
		vlbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		left_panel.add_child(vlbl)

		_left_vol_rows[ck] = {"toggle": tbtn, "bars": bars, "val_lbl": vlbl}

	# 7 位角色头像 System Voice 切换器（独占 _sysvoice_player）
	var sv_title := _make_label("SYSTEM VOICE 角色切换（点击头像试听，独立声道绝不打断剧情语音）", 13, Color(0.86, 0.92, 1.0, 0.95))
	sv_title.position = Vector2(14.0, 224.0)
	sv_title.size = Vector2(464.0, 22.0)
	left_panel.add_child(sv_title)

	for i in range(MAX_SYSVOICE_CHARS):
		var col := i % 4
		var row := int(i / 4)
		var btn := _make_btn("SysVoiceChar_%d" % i, "", 12)
		btn.position = Vector2(14.0 + float(col) * 116.0, 250.0 + float(row) * 66.0)
		btn.size = Vector2(110.0, 58.0)
		btn.visible = false
		btn.gui_input.connect(_on_sysvoice_char_gui_input.bind(i))
		left_panel.add_child(btn)

		var icon := TextureRect.new()
		icon.position = Vector2(4.0, 4.0)
		icon.size = Vector2(50.0, 50.0)
		icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
		btn.add_child(icon)

		var lbl := _make_label("", 12, Color(0.96, 0.98, 1.0, 1.0))
		lbl.position = Vector2(56.0, 18.0)
		lbl.size = Vector2(52.0, 22.0)
		lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		btn.add_child(lbl)

		_sysvoice_char_btns.append({
			"btn": btn,
			"icon": icon,
			"lbl": lbl,
			"char_id": i,
			"sample_voice": "",
			"tex_normal": null,
			"tex_selected": null,
		})

	# VOICE SKIP / MOVIE SKIP 快捷开关
	_voice_skip_btn = _make_btn("VoiceSkipBtn", "VOICE SKIP: ON（切句中断）", 13)
	_voice_skip_btn.position = Vector2(14.0, 394.0)
	_voice_skip_btn.size = Vector2(224.0, 38.0)
	_voice_skip_btn.gui_input.connect(_on_sound_flag_gui_input.bind("cut_voice_on_advance"))
	left_panel.add_child(_voice_skip_btn)

	_movie_skip_btn = _make_btn("MovieSkipBtn", "MOVIE SKIP: ON（允许跳过）", 13)
	_movie_skip_btn.position = Vector2(248.0, 394.0)
	_movie_skip_btn.size = Vector2(230.0, 38.0)
	_movie_skip_btn.gui_input.connect(_on_sound_flag_gui_input.bind("movie_skip_enabled"))
	left_panel.add_child(_movie_skip_btn)

	# 右侧容器：核心角色音量滑块与试听（动态绑定 Rust Profile #670..=695）
	_sound_right_panel = Panel.new()
	var right_panel := _sound_right_panel
	right_panel.position = Vector2(522.0, 12.0)
	right_panel.size = Vector2(484.0, 448.0)
	right_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	right_panel.add_theme_stylebox_override("panel", lsb.duplicate())
	page.add_child(right_panel)

	var rt := _make_label("角色独立语音音量（动态绑定 #670..=695）", 16, Color(1.0, 0.92, 0.68, 1.0))
	rt.position = Vector2(14.0, 10.0)
	rt.size = Vector2(456.0, 24.0)
	right_panel.add_child(rt)

	for i in range(MAX_CHAR_VOL_ROWS):
		var row_ctl := Control.new()
		row_ctl.position = Vector2(12.0, 40.0 + float(i) * 36.0)
		row_ctl.size = Vector2(460.0, 34.0)
		row_ctl.visible = false
		row_ctl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		right_panel.add_child(row_ctl)

		var tbtn := _make_btn("CharVolToggle_%d" % i, "ON", 11)
		tbtn.position = Vector2(0.0, 2.0)
		tbtn.size = Vector2(44.0, 28.0)
		tbtn.gui_input.connect(_on_char_toggle_gui_input.bind(i))
		row_ctl.add_child(tbtn)

		var nlbl := _make_label("", 13, Color(0.95, 0.97, 1.0, 1.0))
		nlbl.position = Vector2(50.0, 6.0)
		nlbl.size = Vector2(96.0, 22.0)
		nlbl.clip_text = true
		row_ctl.add_child(nlbl)

		var slider := HSlider.new()
		slider.name = "CharVolSlider_%d" % i
		slider.position = Vector2(150.0, 8.0)
		slider.size = Vector2(194.0, 18.0)
		slider.min_value = 0.0
		slider.max_value = 100.0
		slider.step = 10.0
		slider.value = 100.0
		slider.mouse_filter = Control.MOUSE_FILTER_STOP
		slider.focus_mode = Control.FOCUS_NONE
		slider.value_changed.connect(_on_char_slider_changed.bind(i))
		row_ctl.add_child(slider)

		var vlbl := _make_label("100%", 12, Color(0.86, 0.92, 1.0, 1.0))
		vlbl.position = Vector2(348.0, 6.0)
		vlbl.size = Vector2(42.0, 22.0)
		vlbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		row_ctl.add_child(vlbl)

		var test_btn := _make_btn("CharVolTest_%d" % i, "试听", 11)
		test_btn.position = Vector2(396.0, 2.0)
		test_btn.size = Vector2(60.0, 28.0)
		test_btn.gui_input.connect(_on_char_test_gui_input.bind(i))
		row_ctl.add_child(test_btn)

		_char_vol_rows.append({
			"row": row_ctl,
			"toggle": tbtn,
			"name_lbl": nlbl,
			"slider": slider,
			"val_lbl": vlbl,
			"test_btn": test_btn,
			"char_id": i,
			"sample_voice": "",
		})


func _build_text_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "Page_text"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["text"] = page

	_text_card = Panel.new()
	var card := _text_card
	card.position = Vector2(92.0, 22.0)
	card.size = Vector2(840.0, 424.0)
	card.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.11, 0.17, 0.90)
	sb.border_color = Color(0.52, 0.62, 0.80, 0.58)
	sb.set_border_width_all(1)
	sb.set_corner_radius_all(6)
	card.add_theme_stylebox_override("panel", sb)
	page.add_child(card)

	var h := _make_label("文字显示速度、快进速度、自动播放与对话框透明度", 18, Color(1.0, 0.92, 0.68, 1.0))
	h.position = Vector2(24.0, 18.0)
	h.size = Vector2(792.0, 28.0)
	card.add_child(h)

	# 1. 文字速度
	var l1 := _make_label("文字速度 (0 = 瞬间显示)", 16)
	l1.position = Vector2(32.0, 68.0)
	l1.size = Vector2(240.0, 28.0)
	card.add_child(l1)
	_text_speed_slider = HSlider.new()
	_text_speed_slider.name = "TextSpeedSlider"
	_text_speed_slider.position = Vector2(280.0, 72.0)
	_text_speed_slider.size = Vector2(400.0, 22.0)
	_text_speed_slider.min_value = 0.0
	_text_speed_slider.max_value = 120.0
	_text_speed_slider.step = 5.0
	_text_speed_slider.mouse_filter = Control.MOUSE_FILTER_STOP
	_text_speed_slider.focus_mode = Control.FOCUS_NONE
	_text_speed_slider.value_changed.connect(_on_text_slider_changed.bind("text_speed_cps"))
	card.add_child(_text_speed_slider)
	_text_speed_val = _make_label("45 字/秒", 15, Color(1.0, 0.95, 0.72, 1.0))
	_text_speed_val.position = Vector2(696.0, 68.0)
	_text_speed_val.size = Vector2(120.0, 28.0)
	card.add_child(_text_speed_val)

	# 2. 快进速度
	var l2 := _make_label("快进间隔 (越小越快)", 16)
	l2.position = Vector2(32.0, 128.0)
	l2.size = Vector2(240.0, 28.0)
	card.add_child(l2)
	_skip_speed_slider = HSlider.new()
	_skip_speed_slider.name = "SkipSpeedSlider"
	_skip_speed_slider.position = Vector2(280.0, 132.0)
	_skip_speed_slider.size = Vector2(400.0, 22.0)
	_skip_speed_slider.min_value = 10.0
	_skip_speed_slider.max_value = 150.0
	_skip_speed_slider.step = 5.0
	_skip_speed_slider.mouse_filter = Control.MOUSE_FILTER_STOP
	_skip_speed_slider.focus_mode = Control.FOCUS_NONE
	_skip_speed_slider.value_changed.connect(_on_text_slider_changed.bind("skip_speed_ms"))
	card.add_child(_skip_speed_slider)
	_skip_speed_val = _make_label("35 ms", 15, Color(1.0, 0.95, 0.72, 1.0))
	_skip_speed_val.position = Vector2(696.0, 128.0)
	_skip_speed_val.size = Vector2(120.0, 28.0)
	card.add_child(_skip_speed_val)

	# 3. 自动速度
	var l3 := _make_label("自动播放等待时长", 16)
	l3.position = Vector2(32.0, 188.0)
	l3.size = Vector2(240.0, 28.0)
	card.add_child(l3)
	_auto_wait_slider = HSlider.new()
	_auto_wait_slider.name = "AutoWaitSlider"
	_auto_wait_slider.position = Vector2(280.0, 192.0)
	_auto_wait_slider.size = Vector2(400.0, 22.0)
	_auto_wait_slider.min_value = 300.0
	_auto_wait_slider.max_value = 5000.0
	_auto_wait_slider.step = 100.0
	_auto_wait_slider.mouse_filter = Control.MOUSE_FILTER_STOP
	_auto_wait_slider.focus_mode = Control.FOCUS_NONE
	_auto_wait_slider.value_changed.connect(_on_text_slider_changed.bind("auto_wait_ms"))
	card.add_child(_auto_wait_slider)
	_auto_wait_val = _make_label("1800 ms", 15, Color(1.0, 0.95, 0.72, 1.0))
	_auto_wait_val.position = Vector2(696.0, 188.0)
	_auto_wait_val.size = Vector2(120.0, 28.0)
	card.add_child(_auto_wait_val)

	# 4. 对话框透明度
	var l4 := _make_label("对话框不透明度", 16)
	l4.position = Vector2(32.0, 248.0)
	l4.size = Vector2(240.0, 28.0)
	card.add_child(l4)
	_opacity_slider = HSlider.new()
	_opacity_slider.name = "DialogOpacitySlider"
	_opacity_slider.position = Vector2(280.0, 252.0)
	_opacity_slider.size = Vector2(400.0, 22.0)
	_opacity_slider.min_value = 20.0
	_opacity_slider.max_value = 100.0
	_opacity_slider.step = 5.0
	_opacity_slider.mouse_filter = Control.MOUSE_FILTER_STOP
	_opacity_slider.focus_mode = Control.FOCUS_NONE
	_opacity_slider.value_changed.connect(_on_text_slider_changed.bind("dialog_opacity"))
	card.add_child(_opacity_slider)
	_opacity_val = _make_label("90%", 15, Color(1.0, 0.95, 0.72, 1.0))
	_opacity_val.position = Vector2(696.0, 248.0)
	_opacity_val.size = Vector2(120.0, 28.0)
	card.add_child(_opacity_val)

	# 对话框透明度实时预览块
	_opacity_preview_panel = Panel.new()
	_opacity_preview_panel.position = Vector2(32.0, 304.0)
	_opacity_preview_panel.size = Vector2(776.0, 92.0)
	_opacity_preview_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var psb := StyleBoxFlat.new()
	psb.bg_color = Color(0.05, 0.07, 0.12, 0.90)
	psb.border_color = Color(0.80, 0.85, 0.96, 0.65)
	psb.set_border_width_all(1)
	psb.set_corner_radius_all(6)
	_opacity_preview_panel.add_theme_stylebox_override("panel", psb)
	card.add_child(_opacity_preview_panel)

	var ptxt := _make_label("【风见雄二】\n这里是对话框透明度与字体可读性的实时预览。", 17)
	ptxt.position = Vector2(20.0, 14.0)
	ptxt.size = Vector2(736.0, 64.0)
	_opacity_preview_panel.add_child(ptxt)


func _build_dialog_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "Page_dialog"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["dialog"] = page

	_dialog_card = Panel.new()
	var card := _dialog_card
	card.position = Vector2(122.0, 26.0)
	card.size = Vector2(780.0, 412.0)
	card.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.11, 0.17, 0.90)
	sb.border_color = Color(0.52, 0.62, 0.80, 0.58)
	sb.set_border_width_all(1)
	sb.set_corner_radius_all(6)
	card.add_theme_stylebox_override("panel", sb)
	page.add_child(card)

	var h := _make_label("确认弹窗偏好（取消勾选后对应操作不再二次弹窗，实时落盘）", 17, Color(1.0, 0.92, 0.68, 1.0))
	h.position = Vector2(26.0, 18.0)
	h.size = Vector2(728.0, 28.0)
	card.add_child(h)

	var specs := [
		{"key": "confirm_jump", "label": "使用 > Next 跳转到下一个选项前弹出确认"},
		{"key": "confirm_save_overwrite", "label": "覆盖已有存档槽位前弹出确认"},
		{"key": "confirm_load", "label": "从存档读取进度前弹出确认"},
		{"key": "confirm_delete", "label": "单槽删除存档前弹出确认（All Delete 始终强制确认）"},
		{"key": "confirm_to_title", "label": "返回标题画面前弹出确认"},
		{"key": "confirm_game_end", "label": "结束游戏退出前弹出确认"},
	]
	for idx in range(specs.size()):
		var k: String = str(specs[idx]["key"])
		var cb := _make_checkbox("DialogCheck_%s" % k, str(specs[idx]["label"]), 16)
		cb.position = Vector2(40.0, 68.0 + float(idx) * 52.0)
		cb.size = Vector2(700.0, 36.0)
		cb.toggled.connect(_on_dialog_check_toggled.bind(k))
		card.add_child(cb)
		_dialog_checks[k] = cb


func _build_progress_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "Page_progress"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["progress"] = page

	_progress_summary_lbl = _make_label("攻略进度总览（$710 ~ $718 实时同步）", 17, Color(1.0, 0.92, 0.68, 1.0))
	_progress_summary_lbl.position = Vector2(28.0, 12.0)
	_progress_summary_lbl.size = Vector2(968.0, 26.0)
	page.add_child(_progress_summary_lbl)

	# 固定 2 列×4 行 = 8 张路线进度卡（运行期严格 0 add_child）
	for i in range(G2_PROGRESS_SPECS.size()):
		var spec: Dictionary = G2_PROGRESS_SPECS[i]
		var col := i % 2
		var row := int(i / 2)
		var c := Panel.new()
		c.name = "ProgressCard_%s" % str(spec["id"])
		c.position = Vector2(28.0 + float(col) * 492.0, 48.0 + float(row) * 102.0)
		c.size = Vector2(476.0, 90.0)
		c.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var sb := StyleBoxFlat.new()
		sb.bg_color = Color(0.09, 0.12, 0.19, 0.92)
		sb.border_color = Color(0.55, 0.66, 0.86, 0.62)
		sb.set_border_width_all(1)
		sb.set_corner_radius_all(6)
		c.add_theme_stylebox_override("panel", sb)
		page.add_child(c)

		var tlbl := _make_label(str(spec["title"]), 15, Color(0.98, 0.96, 0.88, 1.0))
		tlbl.position = Vector2(14.0, 8.0)
		tlbl.size = Vector2(310.0, 24.0)
		c.add_child(tlbl)

		var badge := _make_label("未开始", 12, Color(0.72, 0.80, 0.94, 0.92))
		badge.position = Vector2(332.0, 8.0)
		badge.size = Vector2(130.0, 22.0)
		badge.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		c.add_child(badge)

		var bar := ProgressBar.new()
		bar.name = "ProgressBar_%s" % str(spec["id"])
		bar.position = Vector2(14.0, 38.0)
		bar.size = Vector2(374.0, 18.0)
		bar.min_value = 0.0
		bar.max_value = 100.0
		bar.value = 0.0
		bar.show_percentage = false
		bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var bar_bg := StyleBoxFlat.new()
		bar_bg.bg_color = Color(0.15, 0.21, 0.32, 0.96)
		bar_bg.border_color = Color(0.46, 0.58, 0.78, 0.85)
		bar_bg.set_border_width_all(1)
		bar_bg.set_corner_radius_all(4)
		var bar_fill := StyleBoxFlat.new()
		bar_fill.bg_color = Color(0.26, 0.64, 0.96, 0.98)
		bar_fill.set_corner_radius_all(3)
		bar.add_theme_stylebox_override("background", bar_bg)
		bar.add_theme_stylebox_override("fill", bar_fill)
		c.add_child(bar)

		var plbl := _make_label("0%", 14, Color(1.0, 0.92, 0.56, 1.0))
		plbl.position = Vector2(396.0, 36.0)
		plbl.size = Vector2(66.0, 22.0)
		plbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		c.add_child(plbl)

		var dlbl := _make_label("", 12, Color(0.76, 0.84, 0.96, 0.92))
		dlbl.position = Vector2(14.0, 62.0)
		dlbl.size = Vector2(448.0, 20.0)
		c.add_child(dlbl)

		_progress_cards.append({
			"card": c,
			"spec": spec,
			"title_lbl": tlbl,
			"badge_lbl": badge,
			"bar": bar,
			"pct_lbl": plbl,
			"detail_lbl": dlbl,
		})


func _build_system_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "Page_system"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["system"] = page

	_system_card = Panel.new()
	var card := _system_card
	card.position = Vector2(92.0, 20.0)
	card.size = Vector2(840.0, 428.0)
	card.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.08, 0.11, 0.17, 0.90)
	sb.border_color = Color(0.52, 0.62, 0.80, 0.58)
	sb.set_border_width_all(1)
	sb.set_corner_radius_all(6)
	card.add_theme_stylebox_override("panel", sb)
	page.add_child(card)

	var h := _make_label("System 原生触控设置（彻底替代失效 cs2conf.dll，全平台 1:1 生效）", 17, Color(1.0, 0.92, 0.68, 1.0))
	h.position = Vector2(24.0, 18.0)
	h.size = Vector2(792.0, 28.0)
	card.add_child(h)

	var specs := [
		{"key": "cut_voice_on_advance", "label": "翻页切句时立刻中断未播完的角色语音"},
		{"key": "unread_skip", "label": "允许快进未读文本（关闭时仅快进已读）"},
		{"key": "skip_played_movie", "label": "自动跳过已观看过的过场影片 / 动画"},
		{"key": "fullscreen_mode", "label": "全屏显示模式（PC 端即时切换全屏 / 窗口）"},
		{"key": "preview_unlock_all", "label": "鉴赏全解锁预览（仅临时放行 Extra 浏览，绝不篡改真实通关与 CG 记录）"},
	]
	for idx in range(specs.size()):
		var k: String = str(specs[idx]["key"])
		var cb := _make_checkbox("SystemCheck_%s" % k, str(specs[idx]["label"]), 16)
		cb.position = Vector2(36.0, 66.0 + float(idx) * 56.0)
		cb.size = Vector2(772.0, 38.0)
		cb.toggled.connect(_on_system_check_toggled.bind(k))
		card.add_child(cb)
		_system_checks[k] = cb

	_preview_unlock_status_lbl = _make_label("", 14, Color(0.76, 0.90, 1.0, 0.95))
	_preview_unlock_status_lbl.position = Vector2(36.0, 356.0)
	_preview_unlock_status_lbl.size = Vector2(772.0, 50.0)
	_preview_unlock_status_lbl.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
	card.add_child(_preview_unlock_status_lbl)


func _build_shortcut_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "Page_shortcut"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["shortcut"] = page

	_shortcut_heading = _make_label("iOS 触控手势与键鼠操作说明（替代 PC 键盘快捷键图）", 18, Color(1.0, 0.92, 0.68, 1.0))
	var h := _shortcut_heading
	h.position = Vector2(28.0, 14.0)
	h.size = Vector2(968.0, 28.0)
	page.add_child(h)

	var cards := [
		{"title": "单指轻点 / Space / Enter / 滚轮下", "desc": "打字机播送中：立即显示全句（绝不跳句）\n转场中：先完成转场；播完后推进下一句\nSkip / Auto 激活态轻点：仅停止模式不翻页"},
		{"title": "双指同时触控", "desc": "隐藏 / 恢复全部 UI 与对话框（纯享 CG 与立绘）\n双指全部抬起前锁定防误翻页"},
		{"title": "单指上滑 / 滚轮上", "desc": "上滑超过 80px 或滚轮上滑直接呼出 Log 文本履历\n可在履历中点击喇叭图标重播语音"},
		{"title": "顶栏菜单 / 右键 / ESC", "desc": "随时打开暗色半透明系统菜单（或关闭当前弹窗）\n进行 Save / Load / Sound / Text / Dialog / System 配置"},
		{"title": "右下 6 键 / 按住 Ctrl", "desc": "Skip（快进） / Auto（自动） / Next（跳下一选项）\nPrev（确定性回退） / Q.Save / Q.Load；PC 按住 Ctrl 快进"},
		{"title": "过场影片播放", "desc": "播放前自动清理未引用纹理保障 iOS 内存安全\n允许跳过时轻点画面即可立即结束并释放解码器"},
	]
	for idx in range(cards.size()):
		var col := idx % 2
		var row := int(idx / 2)
		var c := Panel.new()
		c.position = Vector2(28.0 + float(col) * 492.0, 54.0 + float(row) * 134.0)
		c.size = Vector2(474.0, 122.0)
		c.mouse_filter = Control.MOUSE_FILTER_IGNORE
		var sb := StyleBoxFlat.new()
		sb.bg_color = Color(0.09, 0.12, 0.19, 0.90)
		sb.border_color = Color(0.55, 0.66, 0.86, 0.62)
		sb.set_border_width_all(1)
		sb.set_corner_radius_all(6)
		c.add_theme_stylebox_override("panel", sb)
		page.add_child(c)
		_shortcut_cards.append(c)

		var ct := _make_label(str(cards[idx]["title"]), 16, Color(1.0, 0.90, 0.48, 1.0))
		ct.position = Vector2(16.0, 12.0)
		ct.size = Vector2(442.0, 24.0)
		c.add_child(ct)

		var cd := _make_label(str(cards[idx]["desc"]), 13, Color(0.90, 0.93, 0.98, 0.96))
		cd.position = Vector2(16.0, 42.0)
		cd.size = Vector2(442.0, 72.0)
		cd.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
		c.add_child(cd)


func setup(runtime_node: Node, audio_mgr: Node, logical_w: int = 1024, _logical_h: int = 576) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_has_progress_tab = false
	_progress_mode = "none"
	if _runtime != null and _runtime.has_method("get_profile_metadata"):
		var meta: Dictionary = _runtime.call("get_profile_metadata")
		_has_progress_tab = bool(meta.get("has_progress_tab", false))
		_progress_mode = str(meta.get("progress_mode", "g2_routes" if _has_progress_tab else "none"))
	if _nav_buttons.has("progress"):
		(_nav_buttons["progress"] as Button).visible = _has_progress_tab
	if _menu_buttons.has("progress"):
		(_menu_buttons["progress"] as Button).visible = _has_progress_tab
	if _menu_heading_lbl != null:
		_menu_heading_lbl.text = "快捷菜单（8 大入口）" if _has_progress_tab else "快捷菜单（7 大入口）"
	_apply_layout_preset(logical_w >= 1280)
	_populate_sound_profile()


func _apply_layout_preset(use_720p: bool) -> void:
	_is_720p_layout = use_720p
	var w := 1280.0 if use_720p else 1024.0
	var top_h := 56.0 if use_720p else 48.0
	var bot_h := 68.0 if use_720p else 56.0
	var body_h := (720.0 - top_h - bot_h) if use_720p else 472.0

	if _top_bar != null:
		_top_bar.size = Vector2(w, top_h)
	if _title_label != null:
		_title_label.position = Vector2(24.0, 12.0) if use_720p else Vector2(18.0, 10.0)
		_title_label.size = Vector2(320.0, 32.0) if use_720p else Vector2(260.0, 28.0)
		_title_label.add_theme_font_size_override("font_size", 24 if use_720p else 20)
	if _nav_bar != null:
		_nav_bar.position = Vector2(356.0, 10.0) if use_720p else Vector2(280.0, 8.0)
		_nav_bar.size = Vector2(906.0, 36.0) if use_720p else Vector2(732.0, 32.0)
		_nav_bar.add_theme_constant_override("separation", 8 if use_720p else 5)
	var nav_w := (122.0 if _has_progress_tab else 142.0) if use_720p else (96.0 if _has_progress_tab else 110.0)
	var nav_h := 36.0 if use_720p else 32.0
	for nb in _nav_buttons.values():
		var b: Button = nb
		b.custom_minimum_size = Vector2(nav_w, nav_h)
		b.add_theme_font_size_override("font_size", 15 if use_720p else 13)

	if _body_root != null:
		_body_root.position = Vector2(0.0, top_h)
		_body_root.size = Vector2(w, body_h)
	for pg in _pages.values():
		(pg as Control).size = Vector2(w, body_h)

	if _menu_card != null:
		_menu_card.position = Vector2((w - 600.0) * 0.5, (body_h - 404.0) * 0.5) if use_720p else Vector2(212.0, 34.0)

	# Sound 页左右双栏铺满 1280×596（720p）或保持 1024×472（576p）
	if _sound_left_panel != null:
		_sound_left_panel.position = Vector2(22.0, 16.0) if use_720p else Vector2(18.0, 12.0)
		_sound_left_panel.size = Vector2(612.0, 564.0) if use_720p else Vector2(492.0, 448.0)
	if _sound_right_panel != null:
		_sound_right_panel.position = Vector2(648.0, 16.0) if use_720p else Vector2(522.0, 12.0)
		_sound_right_panel.size = Vector2(610.0, 564.0) if use_720p else Vector2(484.0, 448.0)
	if _voice_skip_btn != null:
		_voice_skip_btn.position = Vector2(18.0, 502.0) if use_720p else Vector2(14.0, 394.0)
		_voice_skip_btn.size = Vector2(280.0, 44.0) if use_720p else Vector2(224.0, 38.0)
	if _movie_skip_btn != null:
		_movie_skip_btn.position = Vector2(314.0, 502.0) if use_720p else Vector2(248.0, 394.0)
		_movie_skip_btn.size = Vector2(280.0, 44.0) if use_720p else Vector2(230.0, 38.0)

	if _text_card != null:
		_text_card.position = Vector2((w - 840.0) * 0.5, (body_h - 424.0) * 0.5) if use_720p else Vector2(92.0, 22.0)
	if _dialog_card != null:
		_dialog_card.position = Vector2((w - 780.0) * 0.5, (body_h - 412.0) * 0.5) if use_720p else Vector2(122.0, 26.0)
	if _system_card != null:
		_system_card.position = Vector2((w - 840.0) * 0.5, (body_h - 428.0) * 0.5) if use_720p else Vector2(92.0, 20.0)

	if _progress_summary_lbl != null:
		_progress_summary_lbl.position = Vector2(28.0, 16.0) if use_720p else Vector2(28.0, 12.0)
		_progress_summary_lbl.size = Vector2(w - 56.0, 30.0 if use_720p else 26.0)
		_progress_summary_lbl.add_theme_font_size_override("font_size", 20 if use_720p else 17)
	for i in range(_progress_cards.size()):
		var col := i % 2
		var row := int(i / 2)
		var pc: Dictionary = _progress_cards[i]
		var card_ctl: Control = pc["card"]
		if use_720p:
			card_ctl.position = Vector2(28.0 + float(col) * 620.0, 58.0 + float(row) * 130.0)
			card_ctl.size = Vector2(604.0, 118.0)
			(pc["title_lbl"] as Control).size = Vector2(390.0, 28.0)
			(pc["badge_lbl"] as Control).position = Vector2(420.0, 10.0)
			(pc["badge_lbl"] as Control).size = Vector2(168.0, 26.0)
			(pc["bar"] as Control).position = Vector2(16.0, 48.0)
			(pc["bar"] as Control).size = Vector2(490.0, 22.0)
			(pc["pct_lbl"] as Control).position = Vector2(516.0, 46.0)
			(pc["pct_lbl"] as Control).size = Vector2(72.0, 26.0)
			(pc["detail_lbl"] as Control).position = Vector2(16.0, 82.0)
			(pc["detail_lbl"] as Control).size = Vector2(572.0, 24.0)
		else:
			card_ctl.position = Vector2(28.0 + float(col) * 492.0, 48.0 + float(row) * 102.0)
			card_ctl.size = Vector2(476.0, 90.0)
			(pc["title_lbl"] as Control).size = Vector2(310.0, 24.0)
			(pc["badge_lbl"] as Control).position = Vector2(332.0, 8.0)
			(pc["badge_lbl"] as Control).size = Vector2(130.0, 22.0)
			(pc["bar"] as Control).position = Vector2(14.0, 38.0)
			(pc["bar"] as Control).size = Vector2(374.0, 18.0)
			(pc["pct_lbl"] as Control).position = Vector2(396.0, 36.0)
			(pc["pct_lbl"] as Control).size = Vector2(66.0, 22.0)
			(pc["detail_lbl"] as Control).position = Vector2(14.0, 62.0)
			(pc["detail_lbl"] as Control).size = Vector2(448.0, 20.0)

	if _shortcut_heading != null:
		_shortcut_heading.size = Vector2(w - 56.0, 28.0)
	for i in range(_shortcut_cards.size()):
		var col := i % 2
		var row := int(i / 2)
		var scard: Panel = _shortcut_cards[i]
		if use_720p:
			scard.position = Vector2(40.0 + float(col) * 612.0, 66.0 + float(row) * 168.0)
			scard.size = Vector2(588.0, 152.0)
		else:
			scard.position = Vector2(28.0 + float(col) * 492.0, 54.0 + float(row) * 134.0)
			scard.size = Vector2(474.0, 122.0)

	if _bottom_bar != null:
		_bottom_bar.position = Vector2(0.0, (720.0 - bot_h) if use_720p else 520.0)
		_bottom_bar.size = Vector2(w, bot_h)
	if _sub_label != null:
		_sub_label.position = Vector2(28.0, 22.0) if use_720p else Vector2(22.0, 18.0)
		_sub_label.size = Vector2(640.0, 26.0) if use_720p else Vector2(490.0, 22.0)
	var by := 12.0 if use_720p else 10.0
	var bh := 44.0 if use_720p else 36.0
	if _btn_back != null:
		_btn_back.position = Vector2(706.0, by) if use_720p else Vector2(534.0, by)
		_btn_back.size = Vector2(168.0, bh) if use_720p else Vector2(140.0, bh)
	if _btn_title != null:
		_btn_title.position = Vector2(888.0, by) if use_720p else Vector2(690.0, by)
		_btn_title.size = Vector2(168.0, bh) if use_720p else Vector2(140.0, bh)
	if _btn_game_end != null:
		_btn_game_end.position = Vector2(1070.0, by) if use_720p else Vector2(846.0, by)
		_btn_game_end.size = Vector2(182.0, bh) if use_720p else Vector2(154.0, bh)


func _populate_sound_profile() -> void:
	if _runtime == null or not _runtime.has_method("get_sound_profile"):
		return
	var sp: Dictionary = _runtime.call("get_sound_profile")
	var sv_chars: Array = sp.get("sysvoice_chars", [])
	# 动态适配 System Voice 网格：G1(<=8人) 用 4 列×2 行，G2/G3(9..10人) 用 5 列×2 行，720p 下铺满左栏宽 612px
	var cols := 5 if sv_chars.size() > 8 else 4
	var btn_w := (112.0 if cols == 5 else 138.0) if _is_720p_layout else (90.0 if cols == 5 else 110.0)
	var btn_h := 70.0 if _is_720p_layout else 58.0
	var step_x := (116.0 if cols == 5 else 144.0) if _is_720p_layout else (94.0 if cols == 5 else 116.0)
	var step_y := 80.0 if _is_720p_layout else 66.0
	var sv_y0 := 284.0 if _is_720p_layout else 250.0
	var icon_sz := (44.0 if cols == 5 else 54.0) if _is_720p_layout else (32.0 if cols == 5 else 50.0)
	for i in range(MAX_SYSVOICE_CHARS):
		var slot: Dictionary = _sysvoice_char_btns[i]
		var btn: Button = slot["btn"]
		var icon: TextureRect = slot["icon"]
		var lbl: Label = slot["lbl"]
		if i < sv_chars.size() and sv_chars[i] is Dictionary:
			var sc: Dictionary = sv_chars[i]
			var col := i % cols
			var row := int(i / cols)
			btn.position = Vector2((18.0 if _is_720p_layout else 12.0) + float(col) * step_x, sv_y0 + float(row) * step_y)
			btn.size = Vector2(btn_w, btn_h)
			icon.position = Vector2(4.0 if _is_720p_layout else (2.0 if cols == 5 else 4.0), (btn_h - icon_sz) * 0.5)
			icon.size = Vector2(icon_sz, icon_sz)
			lbl.position = Vector2(icon_sz + 5.0, 10.0)
			lbl.size = Vector2(maxf(btn_w - icon_sz - 8.0, 50.0), btn_h - 20.0)
			lbl.autowrap_mode = TextServer.AUTOWRAP_OFF if cols == 5 else TextServer.AUTOWRAP_ARBITRARY
			lbl.clip_text = true
			lbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
			lbl.add_theme_font_size_override("font_size", (12 if cols == 5 else 14) if _is_720p_layout else (10 if cols == 5 else 12))
			slot["char_id"] = int(sc.get("char_id", i))
			slot["sample_voice"] = str(sc.get("sample_voice", ""))
			lbl.text = str(sc.get("display_name", "角色%d" % (i + 1)))
			var hg3 := str(sc.get("avatar_hg3", "conf_snd"))
			var eid_n := int(sc.get("avatar_entry_normal", 400 + i))
			var eid_s := int(sc.get("avatar_entry_selected", 420 + i))
			if _runtime.has_method("load_ui_hg3_entry"):
				var rn: Dictionary = _runtime.call("load_ui_hg3_entry", hg3, eid_n)
				if bool(rn.get("ok", false)):
					slot["tex_normal"] = rn.get("texture", null)
				var rs: Dictionary = _runtime.call("load_ui_hg3_entry", hg3, eid_s)
				if bool(rs.get("ok", false)):
					slot["tex_selected"] = rs.get("texture", null)
			btn.visible = true
		else:
			btn.visible = false

	var cvols: Array = sp.get("char_volumes", [])
	var row_step := (45.0 if cvols.size() > 9 else 54.0) if _is_720p_layout else (35.0 if cvols.size() > 9 else 46.0)
	var row_y0 := (48.0 if _is_720p_layout else (38.0 if cvols.size() > 9 else 40.0))
	for i in range(MAX_CHAR_VOL_ROWS):
		var r: Dictionary = _char_vol_rows[i]
		var row_ctl: Control = r["row"]
		if i < cvols.size() and cvols[i] is Dictionary:
			var cv: Dictionary = cvols[i]
			row_ctl.position = Vector2(16.0 if _is_720p_layout else 12.0, row_y0 + float(i) * row_step)
			row_ctl.size = Vector2(578.0, 38.0) if _is_720p_layout else Vector2(460.0, 34.0)
			if _is_720p_layout:
				(r["name_lbl"] as Control).size = Vector2(126.0, 24.0)
				(r["slider"] as Control).position = Vector2(182.0, 9.0)
				(r["slider"] as Control).size = Vector2(256.0, 20.0)
				(r["val_lbl"] as Control).position = Vector2(446.0, 7.0)
				(r["test_btn"] as Control).position = Vector2(498.0, 3.0)
				(r["test_btn"] as Control).size = Vector2(74.0, 30.0)
			r["char_id"] = int(cv.get("char_id", i))
			r["sample_voice"] = str(cv.get("sample_voice", ""))
			(r["name_lbl"] as Label).text = str(cv.get("display_name", "角色%d" % i))
			row_ctl.visible = true
		else:
			row_ctl.visible = false


func open_panel(initial_page: String = "menu", from_title: bool = false, recollection_mode: bool = false, dave_sandbox_mode: bool = false) -> void:
	_from_title = from_title
	_recollection_mode = recollection_mode
	_dave_sandbox_mode = dave_sandbox_mode
	var save_blocked := _recollection_mode or _dave_sandbox_mode
	_btn_title.visible = not from_title and not save_blocked
	_nav_buttons["menu"].visible = not from_title
	visible = true
	sync_from_runtime()
	switch_page(initial_page)


func close_panel() -> void:
	visible = false
	if _audio_mgr != null and _audio_mgr.has_method("stop_char_sample"):
		_audio_mgr.call("stop_char_sample")


func switch_page(page_id: String) -> void:
	if not _pages.has(page_id):
		page_id = "sound" if _from_title else "menu"
	_active_page = page_id
	for pid in _pages.keys():
		(_pages[pid] as Control).visible = (pid == page_id)
	for pid in _nav_buttons.keys():
		_style_btn(_nav_buttons[pid], pid == page_id)

	match page_id:
		"menu":
			_title_label.text = "SYSTEM MENU / 系统菜单"
		"sound":
			_title_label.text = "SOUND / 音频与系统语音"
		"text":
			_title_label.text = "TEXT / 文字与速度"
		"dialog":
			_title_label.text = "DIALOG / 确认弹窗"
		"progress":
			_title_label.text = "PROGRESS / 攻略进度"
		"system":
			_title_label.text = "SYSTEM / 原生触控设置"
		"shortcut":
			_title_label.text = "SHORTCUT / iOS 手势"

	sync_from_runtime()


func sync_from_runtime() -> void:
	if _runtime == null:
		return
	_syncing_ui = true
	var prefs: Dictionary = _runtime.call("get_preferences")
	var vm_st: Dictionary = _runtime.call("get_vm_state")
	_recollection_mode = bool(vm_st.get("recollection_mode", _recollection_mode))
	_dave_sandbox_mode = bool(vm_st.get("dave_sandbox_mode", _dave_sandbox_mode))
	var save_blocked := _recollection_mode or _dave_sandbox_mode

	# Menu 按钮状态（回想或戴夫沙箱模式硬锁 Save/Load 并高亮「返回鉴赏 / 返回戴夫选篇页」）
	if _menu_buttons.has("save"):
		var save_btn: Button = _menu_buttons["save"]
		save_btn.disabled = _from_title or save_blocked
		if _dave_sandbox_mode:
			save_btn.text = "Save / 存档（戴夫禁用）"
		elif _recollection_mode:
			save_btn.text = "Save / 存档（回想禁用）"
		else:
			save_btn.text = "Save / 存档"
	if _menu_buttons.has("load"):
		var load_btn: Button = _menu_buttons["load"]
		load_btn.disabled = save_blocked
		if _dave_sandbox_mode:
			load_btn.text = "Load / 读档（戴夫禁用）"
		elif _recollection_mode:
			load_btn.text = "Load / 读档（回想禁用）"
		else:
			load_btn.text = "Load / 读档"
	if _menu_return_extra_btn != null:
		_menu_return_extra_btn.visible = save_blocked
		_menu_return_extra_btn.text = "返回戴夫选篇页 (退出播放)" if _dave_sandbox_mode else "返回鉴赏 (退出回想)"
	if _btn_title != null:
		_btn_title.visible = (not _from_title) and (not save_blocked)

	# Sound 左侧 4 通道
	var left_map := {
		"bgm": {"en": "bgm_enabled", "vol": "bgm_volume", "lbl": "BGM"},
		"se": {"en": "se_enabled", "vol": "se_volume", "lbl": "SE"},
		"voice": {"en": "voice_enabled", "vol": "voice_volume", "lbl": "VOICE"},
		"sysvoice": {"en": "sysvoice_enabled", "vol": "sysvoice_volume", "lbl": "SYS VOICE"},
	}
	for ck in left_map.keys():
		var info: Dictionary = left_map[ck]
		var en := bool(prefs.get(info["en"], true))
		var v := float(prefs.get(info["vol"], 0.8))
		var steps := clampi(int(round(v * 10.0)), 0, VOLUME_STEPS)
		var row: Dictionary = _left_vol_rows[ck]
		var tbtn: Button = row["toggle"]
		tbtn.text = "%s %s" % [str(info["lbl"]), "ON" if en else "OFF"]
		_style_btn(tbtn, en)
		var bars: Array = row["bars"]
		for si in range(bars.size()):
			_style_btn(bars[si], en and (si < steps))
		(row["val_lbl"] as Label).text = "%d%%" % (steps * 10)

	# System Voice 头像选中态与最新 sample_voice（确保 $1001 切换后戴夫试听实时更新）
	var sp: Dictionary = _runtime.call("get_sound_profile")
	var sv_chars: Array = sp.get("sysvoice_chars", [])
	var cur_sv_id := int(prefs.get("sysvoice_char_id", 0))
	for i in range(_sysvoice_char_btns.size()):
		var slot: Dictionary = _sysvoice_char_btns[i]
		var btn: Button = slot["btn"]
		if not btn.visible:
			continue
		if i < sv_chars.size() and sv_chars[i] is Dictionary:
			slot["sample_voice"] = str((sv_chars[i] as Dictionary).get("sample_voice", slot["sample_voice"]))
		var selected := (int(slot["char_id"]) == cur_sv_id)
		_style_btn(btn, selected)
		var icon: TextureRect = slot["icon"]
		var tex: Texture2D = slot["tex_selected"] if (selected and slot["tex_selected"] != null) else slot["tex_normal"]
		icon.texture = tex

	var vskip := bool(prefs.get("cut_voice_on_advance", true))
	_voice_skip_btn.text = "VOICE SKIP: %s（切句中断）" % ("ON" if vskip else "OFF")
	_style_btn(_voice_skip_btn, vskip)

	var mskip := bool(prefs.get("movie_skip_enabled", true))
	_movie_skip_btn.text = "MOVIE SKIP: %s（允许跳过）" % ("ON" if mskip else "OFF")
	_style_btn(_movie_skip_btn, mskip)

	# Sound 右侧分角色独立音量与独立开关（G1: 8 路；G2: 11 路含 $760..770 与 $1001 戴夫试听同步）
	var cvols: Array = sp.get("char_volumes", [])
	for i in range(mini(cvols.size(), _char_vol_rows.size())):
		var cv: Dictionary = cvols[i]
		var r: Dictionary = _char_vol_rows[i]
		r["sample_voice"] = str(cv.get("sample_voice", r["sample_voice"]))
		var en := bool(cv.get("enabled", true))
		var pct := int(round(float(cv.get("volume", 1.0)) * 100.0))
		(r["toggle"] as Button).text = "ON" if en else "OFF"
		_style_btn(r["toggle"], en)
		(r["slider"] as HSlider).value = float(pct)
		(r["val_lbl"] as Label).text = "%d%%" % pct

	# Text 页
	var tcps := int(prefs.get("text_speed_cps", 45))
	_text_speed_slider.value = float(tcps)
	_text_speed_val.text = "瞬间显示" if tcps <= 0 else "%d 字/秒" % tcps

	var sm := int(prefs.get("skip_speed_ms", 35))
	_skip_speed_slider.value = float(sm)
	_skip_speed_val.text = "%d ms" % sm

	var aw := int(prefs.get("auto_wait_ms", 1800))
	_auto_wait_slider.value = float(aw)
	_auto_wait_val.text = "%d ms" % aw

	var op_pct := int(round(float(prefs.get("dialog_opacity", 0.9)) * 100.0))
	_opacity_slider.value = float(op_pct)
	_opacity_val.text = "%d%%" % op_pct
	_opacity_preview_panel.modulate.a = clampf(float(op_pct) / 100.0, 0.2, 1.0)

	# Dialog 页
	(_dialog_checks["confirm_jump"] as CheckBox).button_pressed = not bool(prefs.get("skip_jump_confirm", false))
	(_dialog_checks["confirm_save_overwrite"] as CheckBox).button_pressed = bool(prefs.get("confirm_save_overwrite", true))
	(_dialog_checks["confirm_load"] as CheckBox).button_pressed = bool(prefs.get("confirm_load", true))
	(_dialog_checks["confirm_delete"] as CheckBox).button_pressed = bool(prefs.get("confirm_delete", true))
	(_dialog_checks["confirm_to_title"] as CheckBox).button_pressed = bool(prefs.get("confirm_to_title", true))
	(_dialog_checks["confirm_game_end"] as CheckBox).button_pressed = bool(prefs.get("confirm_game_end", true))

	# System 页
	(_system_checks["cut_voice_on_advance"] as CheckBox).button_pressed = vskip
	(_system_checks["unread_skip"] as CheckBox).button_pressed = not bool(prefs.get("skip_read_only", true))
	(_system_checks["skip_played_movie"] as CheckBox).button_pressed = bool(prefs.get("skip_played_movie", false))
	(_system_checks["fullscreen_mode"] as CheckBox).button_pressed = bool(prefs.get("fullscreen_mode", false))
	var preview_all := bool(prefs.get("preview_unlock_all", false))
	(_system_checks["preview_unlock_all"] as CheckBox).button_pressed = preview_all
	_preview_unlock_status_lbl.text = (
		"当前「一键全解锁预览」已开启：开放全部篇章入口与 Extra 全部鉴赏，关闭后立即恢复真实解锁进度。"
		if preview_all
		else "当前遵循真实通关与游玩解锁进度（开启上方「一键全解锁预览」可无损开放全部篇章与 Extra 内容）。"
	)

	if _has_progress_tab:
		_sync_progress_page()

	_syncing_ui = false


func _count_bits(mask: int, bit_count: int) -> int:
	var c := 0
	for b in range(bit_count):
		if (mask & (1 << b)) != 0:
			c += 1
	return c


func _sync_progress_page() -> void:
	if _runtime == null:
		return
	if _progress_mode == "g3_weighted" and _runtime.has_method("get_g3_progress_summary"):
		_sync_g3_progress_page()
		return
	if not _runtime.has_method("get_global_vars_batch"):
		return
	var gvars: Dictionary = _runtime.call("get_global_vars_batch", PackedInt32Array([710, 711, 712, 713, 714, 715, 716, 717, 718]))
	var total_pct_sum := 0.0
	var cleared_routes := 0
	for card in _progress_cards:
		var spec: Dictionary = card["spec"]
		(card["title_lbl"] as Label).text = str(spec["title"])
		var kind := str(spec["kind"])
		var pct := 0.0
		var detail := ""
		var badge_txt := "未开始"
		var badge_col := Color(0.68, 0.74, 0.86, 0.88)

		if kind == "chapter":
			var vidx := int(spec["var_idx"])
			var raw := int(gvars.get(vidx, 0))
			var max_ch := maxi(int(spec["max_chapters"]), 1)
			if raw >= 100:
				pct = 100.0
				detail = "已完成全篇（$%d = %d）" % [vidx, raw]
				badge_txt = "★ 已通关"
				badge_col = Color(0.55, 1.0, 0.68, 1.0)
				cleared_routes += 1
			elif raw > 0:
				var cur := clampi(raw, 0, max_ch)
				pct = clampf(float(cur) * 100.0 / float(max_ch + 1), 1.0, 99.0)
				detail = "当前章节进度：%d / %d（$%d = %d）" % [cur, max_ch, vidx, raw]
				badge_txt = "攻略中"
				badge_col = Color(1.0, 0.90, 0.48, 1.0)
			else:
				pct = 0.0
				detail = "尚未开始（$%d = 0）" % vidx
		elif kind == "dave_bits":
			var vidx := int(spec["var_idx"])
			var mask := int(gvars.get(vidx, 0))
			var max_cnt := int(spec["max_count"])
			var cnt := _count_bits(mask, max_cnt)
			pct = float(cnt) * 100.0 / float(maxi(max_cnt, 1))
			detail = "已通关频道：%d / %d（$%d = 0x%X）" % [cnt, max_cnt, vidx, mask]
			if cnt >= max_cnt:
				badge_txt = "★ 全制霸"
				badge_col = Color(0.55, 1.0, 0.68, 1.0)
				cleared_routes += 1
			elif cnt > 0:
				badge_txt = "进行中"
				badge_col = Color(1.0, 0.90, 0.48, 1.0)
		elif kind == "ss_bits":
			var m717 := int(gvars.get(int(spec["var_idx_lo"]), 0))
			var m718 := int(gvars.get(int(spec["var_idx_hi"]), 0))
			var max_cnt := int(spec["max_count"])
			var cnt := _count_bits(m717, 31) + _count_bits(m718, 2)
			pct = float(cnt) * 100.0 / float(maxi(max_cnt, 1))
			detail = "已读短篇：%d / %d（$717=0x%X, $718=0x%X）" % [cnt, max_cnt, m717, m718]
			if cnt >= max_cnt:
				badge_txt = "★ 全读破"
				badge_col = Color(0.55, 1.0, 0.68, 1.0)
				cleared_routes += 1
			elif cnt > 0:
				badge_txt = "阅读中"
				badge_col = Color(1.0, 0.90, 0.48, 1.0)

		total_pct_sum += pct
		(card["bar"] as ProgressBar).value = pct
		(card["pct_lbl"] as Label).text = "%d%%" % int(round(pct))
		(card["detail_lbl"] as Label).text = detail
		var blbl: Label = card["badge_lbl"]
		blbl.text = badge_txt
		blbl.add_theme_color_override("font_color", badge_col)

	var avg_pct := int(round(total_pct_sum / float(maxi(_progress_cards.size(), 1))))
	if _progress_summary_lbl != null:
		_progress_summary_lbl.text = "攻略进度总览（总达成率 %d%%  |  已完成 %d / %d 路线）" % [
			avg_pct, cleared_routes, _progress_cards.size()
		]


func _sync_g3_progress_page() -> void:
	var p: Dictionary = _runtime.call("get_g3_progress_summary")
	var dave_cat: Dictionary = _runtime.call("get_g3_dave_catalog") if _runtime.has_method("get_g3_dave_catalog") else {}
	var pro_seen := int(dave_cat.get("prologue_seen_count", 0))
	var pro_total := maxi(int(dave_cat.get("prologue_total", 31)), 1)
	var raw_721 := int(dave_cat.get("raw_721", 0))
	var dave_ep_read := _count_bits(raw_721, 8)
	var dave_collect_pct := int(round((float(pro_seen) / float(pro_total) * 50.0) + (float(dave_ep_read) / 8.0 * 50.0)))

	var rows := [
		{"pct": int(p.get("overall_pct", 0)),     "detail": "conf_progless 加权总达成率（主线 + 场景回想综合）"},
		{"pct": int(p.get("main_pct", 0)),        "detail": "首周目主线单线进度（与正篇 Blanc Aile 同步）"},
		{"pct": int(p.get("bla_pct", 0)),         "detail": "正篇 Blanc Aile 攻略进度（$710 / 42 幕）"},
		{"pct": int(p.get("pro_pct", 0)),         "detail": "序章 Prologue 攻略进度（$712 / 14 幕）"},
		{"pct": int(p.get("aft_pct", 0)),         "detail": "后日谈 After 攻略进度（$711 / 8 幕）"},
		{"pct": int(p.get("dav_pct", 0)),         "detail": "戴夫冲冲频道攻略进度（$721 / 8 篇特辑）"},
		{"pct": int(p.get("scene_total_pct", 0)), "detail": "全作场景回想收集率（72 幕总计）"},
		{"pct": dave_collect_pct,                 "detail": "前戏已看：%d / %d 篇  |  特辑已读：%d / 8 篇" % [pro_seen, pro_total, dave_ep_read]},
	]
	for i in range(mini(rows.size(), _progress_cards.size())):
		var card: Dictionary = _progress_cards[i]
		var pct := clampi(int(rows[i]["pct"]), 0, 100)
		(card["title_lbl"] as Label).text = G3_PROGRESS_CARD_TITLES[i]
		(card["bar"] as ProgressBar).value = float(pct)
		(card["pct_lbl"] as Label).text = "%d%%" % pct
		(card["detail_lbl"] as Label).text = str(rows[i]["detail"])
		var blbl: Label = card["badge_lbl"]
		if pct >= 100:
			blbl.text = "★ 100% 达成"
			blbl.add_theme_color_override("font_color", Color(0.55, 1.0, 0.68, 1.0))
		elif pct > 0:
			blbl.text = "攻略中"
			blbl.add_theme_color_override("font_color", Color(1.0, 0.90, 0.48, 1.0))
		else:
			blbl.text = "未开始"
			blbl.add_theme_color_override("font_color", Color(0.68, 0.74, 0.86, 0.88))

	if _progress_summary_lbl != null:
		var raw_525 := int(p.get("raw_525", 0))
		var unlocked_routes := bool(p.get("unlocked_all_routes", false))
		_progress_summary_lbl.text = "《灰色的乐园》攻略进度统计  |  综合：%d%%  |  主线：%d%%  |  场景：%d%%  |  4 篇章：%s" % [
			int(p.get("overall_pct", 0)),
			int(p.get("main_pct", 0)),
			int(p.get("scene_total_pct", 0)),
			"已通关解锁" if raw_525 != 0 else ("预览已全开" if unlocked_routes else "首周目进行中"),
		]


func _on_nav_btn_gui_input(event: InputEvent, pid: String) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		switch_page(pid)
		if _audio_mgr != null and _audio_mgr.has_method("play_sysvoice_event"):
			match pid:
				"sound": _audio_mgr.call("play_sysvoice_event", "sound_tab")
				"text": _audio_mgr.call("play_sysvoice_event", "text_tab")
				"dialog": _audio_mgr.call("play_sysvoice_event", "dialog_tab")
				"progress": _audio_mgr.call("play_sysvoice_event", "progress_tab")
				"shortcut": _audio_mgr.call("play_sysvoice_event", "shortcut_tab")


func _on_menu_entry_gui_input(event: InputEvent, mid: String) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	match mid:
		"save":
			if not _from_title and not _recollection_mode and not _dave_sandbox_mode:
				open_save_requested.emit()
		"load":
			if not _recollection_mode and not _dave_sandbox_mode:
				open_load_requested.emit()
		"sound", "text", "dialog", "progress", "shortcut", "system":
			switch_page(mid)
		"return_extra":
			if _dave_sandbox_mode:
				return_to_dave_requested.emit()
			elif _recollection_mode:
				return_to_extra_requested.emit()


func _on_left_sound_toggle(event: InputEvent, ck: String) -> void:
	if not _is_left_or_touch_press(event) or _runtime == null:
		return
	get_viewport().set_input_as_handled()
	var pref_key := "%s_enabled" % ck
	var prefs: Dictionary = _runtime.call("get_preferences")
	var new_val := not bool(prefs.get(pref_key, true))
	_runtime.call("set_preference", pref_key, new_val)
	if _audio_mgr != null:
		_audio_mgr.call("refresh_volumes_from_prefs")
	sync_from_runtime()
	preferences_changed.emit()


func _on_left_sound_step(event: InputEvent, ck: String, step_val: int) -> void:
	if not _is_left_or_touch_press(event) or _runtime == null:
		return
	get_viewport().set_input_as_handled()
	var pref_key := "%s_volume" % ck
	_runtime.call("set_preference", pref_key, clampf(float(step_val) / 10.0, 0.0, 1.0))
	_runtime.call("set_preference", "%s_enabled" % ck, true)
	if _audio_mgr != null:
		_audio_mgr.call("refresh_volumes_from_prefs")
		if ck == "sysvoice" and _audio_mgr.has_method("play_sysvoice_event"):
			_audio_mgr.call("play_sysvoice_event", "select_char")
	sync_from_runtime()
	preferences_changed.emit()


func _on_sysvoice_char_gui_input(event: InputEvent, idx: int) -> void:
	if not _is_left_or_touch_press(event) or _runtime == null:
		return
	get_viewport().set_input_as_handled()
	if idx < 0 or idx >= _sysvoice_char_btns.size():
		return
	var slot: Dictionary = _sysvoice_char_btns[idx]
	var cid := int(slot["char_id"])
	_runtime.call("set_preference", "sysvoice_char_id", cid)
	_runtime.call("set_preference", "sysvoice_enabled", true)
	sync_from_runtime()
	# 独占 _sysvoice_player 试听，狂点先 stop() 防叠音，绝不打断剧情 VOICE
	if _audio_mgr != null and _audio_mgr.has_method("play_sysvoice_asset"):
		_audio_mgr.call("play_sysvoice_asset", str(slot["sample_voice"]))
	preferences_changed.emit()


func _on_sound_flag_gui_input(event: InputEvent, pref_key: String) -> void:
	if not _is_left_or_touch_press(event) or _runtime == null:
		return
	get_viewport().set_input_as_handled()
	var prefs: Dictionary = _runtime.call("get_preferences")
	_runtime.call("set_preference", pref_key, not bool(prefs.get(pref_key, true)))
	sync_from_runtime()
	preferences_changed.emit()


func _on_char_toggle_gui_input(event: InputEvent, row_idx: int) -> void:
	if not _is_left_or_touch_press(event) or _runtime == null:
		return
	get_viewport().set_input_as_handled()
	var r: Dictionary = _char_vol_rows[row_idx]
	var cid := int(r["char_id"])
	var sp: Dictionary = _runtime.call("get_sound_profile")
	var cvols: Array = sp.get("char_volumes", [])
	var cur_en := true
	if row_idx < cvols.size():
		cur_en = bool((cvols[row_idx] as Dictionary).get("enabled", true))
	_runtime.call("set_char_enabled", cid, not cur_en)
	if _audio_mgr != null:
		_audio_mgr.call("refresh_volumes_from_prefs")
	sync_from_runtime()
	preferences_changed.emit()


func _on_char_slider_changed(new_val: float, row_idx: int) -> void:
	if _syncing_ui or _runtime == null:
		return
	var r: Dictionary = _char_vol_rows[row_idx]
	var cid := int(r["char_id"])
	_runtime.call("set_char_volume", cid, clampf(new_val / 100.0, 0.0, 1.0))
	(r["val_lbl"] as Label).text = "%d%%" % int(round(new_val))
	if _audio_mgr != null:
		_audio_mgr.call("refresh_volumes_from_prefs")
	preferences_changed.emit()


func _on_char_test_gui_input(event: InputEvent, row_idx: int) -> void:
	if not _is_left_or_touch_press(event) or _audio_mgr == null:
		return
	get_viewport().set_input_as_handled()
	var r: Dictionary = _char_vol_rows[row_idx]
	if _audio_mgr.has_method("play_char_sample"):
		_audio_mgr.call("play_char_sample", int(r["char_id"]), str(r["sample_voice"]))


func _on_text_slider_changed(new_val: float, pref_key: String) -> void:
	if _syncing_ui or _runtime == null:
		return
	match pref_key:
		"text_speed_cps":
			var v := int(round(new_val))
			_runtime.call("set_preference", "text_speed_cps", v)
			_text_speed_val.text = "瞬间显示" if v <= 0 else "%d 字/秒" % v
		"skip_speed_ms":
			var v := int(round(new_val))
			_runtime.call("set_preference", "skip_speed_ms", v)
			_skip_speed_val.text = "%d ms" % v
		"auto_wait_ms":
			var v := int(round(new_val))
			_runtime.call("set_preference", "auto_wait_ms", v)
			_auto_wait_val.text = "%d ms" % v
		"dialog_opacity":
			var frac := clampf(new_val / 100.0, 0.2, 1.0)
			_runtime.call("set_preference", "dialog_opacity", frac)
			_opacity_val.text = "%d%%" % int(round(new_val))
			_opacity_preview_panel.modulate.a = frac
	preferences_changed.emit()


func _on_dialog_check_toggled(pressed: bool, key: String) -> void:
	if _syncing_ui or _runtime == null:
		return
	if key == "confirm_jump":
		_runtime.call("set_preference", "skip_jump_confirm", not pressed)
	else:
		_runtime.call("set_preference", key, pressed)
	preferences_changed.emit()


func _on_system_check_toggled(pressed: bool, key: String) -> void:
	if _syncing_ui or _runtime == null:
		return
	match key:
		"unread_skip":
			_runtime.call("set_preference", "skip_read_only", not pressed)
		"fullscreen_mode":
			_runtime.call("set_preference", "fullscreen_mode", pressed)
			if not DisplayServer.get_name().to_lower().contains("headless"):
				var mode := DisplayServer.WINDOW_MODE_FULLSCREEN if pressed else DisplayServer.WINDOW_MODE_WINDOWED
				DisplayServer.window_set_mode(mode)
		_:
			_runtime.call("set_preference", key, pressed)
	sync_from_runtime()
	preferences_changed.emit()


func _on_bottom_btn_gui_input(event: InputEvent, action: String) -> void:
	if not _is_left_or_touch_press(event):
		return
	get_viewport().set_input_as_handled()
	match action:
		"back":
			back_requested.emit()
		"title":
			title_requested.emit()
		"game_end":
			game_end_requested.emit()


func get_debug_stats() -> Dictionary:
	var vis_sv := 0
	for s in _sysvoice_char_btns:
		if (s["btn"] as Button).visible:
			vis_sv += 1
	var vis_cv := 0
	for r in _char_vol_rows:
		if (r["row"] as Control).visible:
			vis_cv += 1
	return {
		"visible": visible,
		"active_page": _active_page,
		"recollection_mode": _recollection_mode,
		"dave_sandbox_mode": _dave_sandbox_mode,
		"has_progress_tab": _has_progress_tab,
		"progress_mode": _progress_mode,
		"is_720p_layout": _is_720p_layout,
		"visible_sysvoice_count": vis_sv,
		"visible_char_vol_count": vis_cv,
		"progress_summary": _progress_summary_lbl.text if _progress_summary_lbl != null else "",
		"runtime_add_child_count": _runtime_add_child_count,
	}


func get_char_toggle_global_rect(row_idx: int) -> Rect2:
	if row_idx >= 0 and row_idx < _char_vol_rows.size() and (_char_vol_rows[row_idx]["row"] as Control).visible:
		return (_char_vol_rows[row_idx]["toggle"] as Control).get_global_rect()
	return Rect2()


func get_nav_btn_global_rect(page_id: String) -> Rect2:
	if _nav_buttons.has(page_id) and (_nav_buttons[page_id] as Control).visible:
		return (_nav_buttons[page_id] as Control).get_global_rect()
	return Rect2()


func get_sysvoice_btn_global_rect(idx: int) -> Rect2:
	if idx >= 0 and idx < _sysvoice_char_btns.size():
		return (_sysvoice_char_btns[idx]["btn"] as Control).get_global_rect()
	return Rect2()


func _exit_tree() -> void:
	for slot in _sysvoice_char_btns:
		if slot.has("icon") and slot["icon"] != null:
			(slot["icon"] as TextureRect).texture = null
		slot["tex_normal"] = null
		slot["tex_selected"] = null
