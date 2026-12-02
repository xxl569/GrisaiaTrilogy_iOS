extends CanvasLayer
class_name ModalLayer
## 第四层模态与启动/标题层（CanvasLayer 30）：
## 1. 启动流程：Frontwing Logo (fwlogo.hg3) -> 10 周年金标 (10thlogo.hg3) -> 18 禁警示 (caution1.hg3)；
## 2. 标题画面：复用 VFS title.hg3 底图/标题艺术字/版权条 + 居中竖排 5 项按钮（开始游戏/继续游戏/环境设置/鉴赏信息/结束游戏）；
## 3. `> Next` 跳下一选项确认弹窗（复用 conf_jump.hg3 底框 + Yes/No + 底部“下次不再提示”复选框持久化至 GlobalState）；
## 4. 轻量 Toast 提示条（Q.Save/Q.Load 反馈与 Batch 3B 占位入口提示）。

signal intro_completed
signal title_action_requested(action_id: String)
signal jump_confirm_answered(confirmed: bool, skip_next_time: bool)
signal generic_confirm_answered(action_tag: String, choice: String) # "yes" | "no" | "alt"
signal byoa_rescan_requested

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const MetaSaveLoadPanelScript := preload("res://scripts/meta_save_load_panel.gd")
const MetaConfigPanelScript := preload("res://scripts/meta_config_panel.gd")
const MetaLogPanelScript := preload("res://scripts/meta_log_panel.gd")
const MetaExtraPanelScript := preload("res://scripts/meta_extra_panel.gd")
const MetaScenarioSelectPanelScript := preload("res://scripts/meta_scenario_select_panel.gd")
const MetaShortStoryPanelScript := preload("res://scripts/meta_short_story_panel.gd")
const MetaG3StartSelectPanelScript := preload("res://scripts/meta_g3_start_select_panel.gd")
const MetaG3DaveSelectPanelScript := preload("res://scripts/meta_g3_dave_select_panel.gd")

const DEFAULT_INTRO_SLIDES := [
	{"asset": "fwlogo", "entry": 0, "hold_sec": 1.1, "label": "Frontwing"},
	{"asset": "10thlogo", "entry": 0, "hold_sec": 1.0, "label": "Frontwing 10th Anniversary"},
	{"asset": "caution1", "entry": 0, "hold_sec": 1.4, "label": "18+ Caution"},
]
const TITLE_LAYER_POOL_SIZE := 6

const TITLE_ITEMS := [
	{"id": "new_game", "label": "开始游戏",   "sub": "はじめから"},
	{"id": "continue", "label": "继续游戏",   "sub": "つづきから"},
	{"id": "config",   "label": "环境设置",   "sub": "環境設定"},
	{"id": "extra",    "label": "信息 / 鉴赏", "sub": "インフォメーション"},
	{"id": "exit",     "label": "结束游戏",   "sub": "ゲーム終了"},
]

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _logical_size := Vector2(1024.0, 576.0)

# 预建元系统面板与第二/三部独有面板（全部在 _ready 一次性实例化，运行期严格 0 add_child）
var save_load_panel: MetaSaveLoadPanelScript = null
var config_panel: MetaConfigPanelScript = null
var log_panel: MetaLogPanelScript = null
var extra_panel: MetaExtraPanelScript = null
var scenario_select_panel: MetaScenarioSelectPanelScript = null
var short_story_panel: MetaShortStoryPanelScript = null
var g3_start_select_panel: MetaG3StartSelectPanelScript = null
var g3_dave_select_panel: MetaG3DaveSelectPanelScript = null
var _title_active_bg_entry: int = 0

var _intro_slides: Array[Dictionary] = []
var _profile_meta: Dictionary = {}

# 通用确认弹窗（All Delete / 单删 / 覆盖 / 读档 / 回标题 / 退出游戏）
var _confirm_blocker: Control = null
var _confirm_title_lbl: Label = null
var _confirm_msg_lbl: Label = null
var _confirm_yes_btn: Button = null
var _confirm_alt_btn: Button = null
var _confirm_no_btn: Button = null
var _confirm_action_tag: String = ""

# 启动 Splash 覆盖层
var _intro_root: ColorRect = null
var _intro_tex: TextureRect = null
var _intro_fallback_label: Label = null
var _intro_index: int = -1
var _intro_tween: Tween = null
var _intro_active: bool = false

# 标题画面覆盖层
var _title_root: Control = null
var _title_bg_layers: Array[TextureRect] = []
var _title_logo: TextureRect = null
var _title_copyright: TextureRect = null
var _title_vbox: VBoxContainer = null
var _title_buttons: Dictionary = {} # action_id -> Button

# Next 跳下一选项确认弹窗
var _jump_blocker: Control = null
var _jump_panel_tex: TextureRect = null
var _jump_checkbox: CheckBox = null
var _jump_yes_btn: Button = null
var _jump_no_btn: Button = null

# Toast 提示条
var _toast_panel: PanelContainer = null
var _toast_label: Label = null
var _toast_tween: Tween = null

# 首次启动中文 BYOA 导入指引页（未齐备前严禁调用 Cs2Runtime.init_engine*）
var _byoa_blocker: Control = null
var _byoa_title_lbl: Label = null
var _byoa_steps_lbl: Label = null
var _byoa_progress_lbl: Label = null
var _byoa_path_lbl: Label = null
var _byoa_missing_lbl: Label = null
var _byoa_rescan_btn: Button = null
var _byoa_last_report: Dictionary = {}


func _ready() -> void:
	layer = 30
	_font = load(FONT_PATH)
	_build_intro_ui()
	_build_title_ui()
	_build_meta_panels()
	_build_jump_confirm_ui()
	_build_generic_confirm_ui()
	_build_byoa_guide_ui()
	_build_toast_ui()


func _build_meta_panels() -> void:
	scenario_select_panel = MetaScenarioSelectPanelScript.new()
	add_child(scenario_select_panel)

	short_story_panel = MetaShortStoryPanelScript.new()
	add_child(short_story_panel)

	g3_start_select_panel = MetaG3StartSelectPanelScript.new()
	add_child(g3_start_select_panel)

	g3_dave_select_panel = MetaG3DaveSelectPanelScript.new()
	add_child(g3_dave_select_panel)

	save_load_panel = MetaSaveLoadPanelScript.new()
	add_child(save_load_panel)

	config_panel = MetaConfigPanelScript.new()
	add_child(config_panel)

	log_panel = MetaLogPanelScript.new()
	add_child(log_panel)

	extra_panel = MetaExtraPanelScript.new()
	add_child(extra_panel)


func _build_generic_confirm_ui() -> void:
	_confirm_blocker = Control.new()
	_confirm_blocker.name = "GenericConfirmModal"
	_confirm_blocker.mouse_filter = Control.MOUSE_FILTER_STOP
	_confirm_blocker.visible = false
	_confirm_blocker.gui_input.connect(func(ev: InputEvent) -> void:
		if ev is InputEventMouseButton or ev is InputEventScreenTouch:
			get_viewport().set_input_as_handled()
	)
	add_child(_confirm_blocker)
	_confirm_blocker.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var dim := ColorRect.new()
	dim.color = Color(0.0, 0.0, 0.0, 0.62)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_confirm_blocker.add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var card := Panel.new()
	card.name = "GenericConfirmCard"
	card.anchor_left = 0.5
	card.anchor_top = 0.5
	card.anchor_right = 0.5
	card.anchor_bottom = 0.5
	card.offset_left = -240.0
	card.offset_top = -108.0
	card.offset_right = 240.0
	card.offset_bottom = 108.0
	card.mouse_filter = Control.MOUSE_FILTER_STOP
	var csb := StyleBoxFlat.new()
	csb.bg_color = Color(0.07, 0.10, 0.16, 0.97)
	csb.border_color = Color(0.85, 0.90, 1.0, 0.85)
	csb.set_border_width_all(2)
	csb.set_corner_radius_all(8)
	card.add_theme_stylebox_override("panel", csb)
	_confirm_blocker.add_child(card)

	_confirm_title_lbl = Label.new()
	_confirm_title_lbl.position = Vector2(20.0, 16.0)
	_confirm_title_lbl.size = Vector2(440.0, 28.0)
	_confirm_title_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_confirm_title_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_confirm_title_lbl.add_theme_font_override("font", _font)
	_confirm_title_lbl.add_theme_font_size_override("font_size", 19)
	_confirm_title_lbl.add_theme_color_override("font_color", Color(1.0, 0.92, 0.60, 1.0))
	card.add_child(_confirm_title_lbl)

	_confirm_msg_lbl = Label.new()
	_confirm_msg_lbl.position = Vector2(24.0, 52.0)
	_confirm_msg_lbl.size = Vector2(432.0, 74.0)
	_confirm_msg_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_confirm_msg_lbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_confirm_msg_lbl.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
	_confirm_msg_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_confirm_msg_lbl.add_theme_font_override("font", _font)
	_confirm_msg_lbl.add_theme_font_size_override("font_size", 16)
	_confirm_msg_lbl.add_theme_color_override("font_color", Color(0.96, 0.98, 1.0, 1.0))
	card.add_child(_confirm_msg_lbl)

	_confirm_yes_btn = _make_modal_btn("ConfirmYesBtn", "确认 (Yes)", Vector2(48.0, 146.0), Vector2(124.0, 42.0))
	_confirm_yes_btn.gui_input.connect(_on_generic_confirm_btn.bind("yes"))
	card.add_child(_confirm_yes_btn)

	_confirm_alt_btn = _make_modal_btn("ConfirmAltBtn", "返回标题", Vector2(178.0, 146.0), Vector2(124.0, 42.0))
	_confirm_alt_btn.visible = false
	_confirm_alt_btn.gui_input.connect(_on_generic_confirm_btn.bind("alt"))
	card.add_child(_confirm_alt_btn)

	_confirm_no_btn = _make_modal_btn("ConfirmNoBtn", "取消 (No)", Vector2(308.0, 146.0), Vector2(124.0, 42.0))
	_confirm_no_btn.gui_input.connect(_on_generic_confirm_btn.bind("no"))
	card.add_child(_confirm_no_btn)


func _build_intro_ui() -> void:
	_intro_root = ColorRect.new()
	_intro_root.name = "IntroOverlay"
	_intro_root.color = Color(0.0, 0.0, 0.0, 1.0)
	_intro_root.mouse_filter = Control.MOUSE_FILTER_STOP
	_intro_root.visible = false
	_intro_root.gui_input.connect(_on_intro_gui_input)
	add_child(_intro_root)
	_intro_root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_intro_tex = TextureRect.new()
	_intro_tex.name = "IntroSlideTex"
	_intro_tex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_intro_tex.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_intro_tex.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_intro_root.add_child(_intro_tex)
	_intro_tex.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_intro_fallback_label = Label.new()
	_intro_fallback_label.name = "IntroFallbackLabel"
	_intro_fallback_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_intro_fallback_label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_intro_fallback_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_intro_fallback_label.add_theme_font_override("font", _font)
	_intro_fallback_label.add_theme_font_size_override("font_size", 32)
	_intro_fallback_label.visible = false
	_intro_root.add_child(_intro_fallback_label)
	_intro_fallback_label.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)


func _build_title_ui() -> void:
	_title_root = Control.new()
	_title_root.name = "TitleOverlay"
	_title_root.mouse_filter = Control.MOUSE_FILTER_STOP
	_title_root.visible = false
	_title_root.gui_input.connect(func(ev: InputEvent) -> void:
		if ev is InputEventMouseButton or ev is InputEventScreenTouch:
			get_viewport().set_input_as_handled()
	)
	add_child(_title_root)
	_title_root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var fallback_bg := ColorRect.new()
	fallback_bg.name = "TitleFallbackBg"
	fallback_bg.color = Color(0.84, 0.87, 0.91, 1.0)
	fallback_bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_title_root.add_child(fallback_bg)
	fallback_bg.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	# title.hg3 动态叠层槽池（固定 6 槽，G1 加载 0..5，G2 加载 3/4/5，运行期 0 add_child）
	for i in range(TITLE_LAYER_POOL_SIZE):
		var tr := TextureRect.new()
		tr.name = "TitleBg_%d" % i
		tr.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		tr.stretch_mode = TextureRect.STRETCH_SCALE
		tr.mouse_filter = Control.MOUSE_FILTER_IGNORE
		tr.visible = false
		_title_root.add_child(tr)
		_title_bg_layers.append(tr)

	# 保留占位引用以兼容旧调用（实际标题图层由 _title_bg_layers 按 Profile 动态顺序渲染）
	_title_logo = _title_bg_layers[TITLE_LAYER_POOL_SIZE - 1]
	_title_copyright = _title_bg_layers[TITLE_LAYER_POOL_SIZE - 2]

	# 居中竖排 5 项清晰中文菜单按钮（严格复刻 PC 视频布局：1024x576 下居中 y=326..538，支持 1280x720 居中缩放）
	_title_vbox = VBoxContainer.new()
	_title_vbox.name = "TitleMenuVBox"
	_title_vbox.position = Vector2(362.0, 326.0)
	_title_vbox.size = Vector2(300.0, 212.0)
	_title_vbox.add_theme_constant_override("separation", 6)
	_title_vbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_title_root.add_child(_title_vbox)
	var vbox := _title_vbox

	for item in TITLE_ITEMS:
		var aid: String = str(item["id"])
		var btn := Button.new()
		btn.name = "TitleBtn_%s" % aid
		btn.text = str(item["label"])
		btn.custom_minimum_size = Vector2(300.0, 36.0)
		btn.mouse_filter = Control.MOUSE_FILTER_STOP
		btn.focus_mode = Control.FOCUS_NONE
		if _font != null:
			btn.add_theme_font_override("font", _font)
		btn.add_theme_font_size_override("font_size", 20)
		btn.add_theme_color_override("font_color", Color(0.98, 0.98, 1.0, 1.0))
		btn.add_theme_color_override("font_hover_color", Color(1.0, 0.91, 0.45, 1.0))
		btn.add_theme_color_override("font_pressed_color", Color(1.0, 0.78, 0.25, 1.0))
		btn.add_theme_color_override("font_outline_color", Color(0.06, 0.08, 0.14, 0.95))
		btn.add_theme_constant_override("outline_size", 4)

		var sn := StyleBoxFlat.new()
		sn.bg_color = Color(0.08, 0.11, 0.18, 0.56)
		sn.border_color = Color(0.88, 0.91, 0.98, 0.45)
		sn.set_border_width_all(1)
		sn.set_corner_radius_all(4)
		var sh := sn.duplicate()
		sh.bg_color = Color(0.16, 0.22, 0.35, 0.86)
		sh.border_color = Color(1.0, 0.88, 0.45, 0.92)
		var sp := sh.duplicate()
		sp.bg_color = Color(0.26, 0.34, 0.50, 0.95)
		btn.add_theme_stylebox_override("normal", sn)
		btn.add_theme_stylebox_override("hover", sh)
		btn.add_theme_stylebox_override("pressed", sp)

		btn.gui_input.connect(_on_title_btn_gui_input.bind(aid))
		vbox.add_child(btn)
		_title_buttons[aid] = btn


func _build_jump_confirm_ui() -> void:
	_jump_blocker = Control.new()
	_jump_blocker.name = "JumpConfirmModal"
	_jump_blocker.mouse_filter = Control.MOUSE_FILTER_STOP
	_jump_blocker.visible = false
	_jump_blocker.gui_input.connect(func(ev: InputEvent) -> void:
		if ev is InputEventMouseButton or ev is InputEventScreenTouch:
			get_viewport().set_input_as_handled()
	)
	add_child(_jump_blocker)
	_jump_blocker.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var dim := ColorRect.new()
	dim.color = Color(0.0, 0.0, 0.0, 0.52)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_jump_blocker.add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var card := Panel.new()
	card.name = "JumpCard"
	card.anchor_left = 0.5
	card.anchor_top = 0.5
	card.anchor_right = 0.5
	card.anchor_bottom = 0.5
	card.offset_left = -200.0
	card.offset_top = -120.0
	card.offset_right = 200.0
	card.offset_bottom = 94.0
	card.mouse_filter = Control.MOUSE_FILTER_STOP
	var csb := StyleBoxFlat.new()
	csb.bg_color = Color(0.07, 0.09, 0.14, 0.94)
	csb.border_color = Color(0.76, 0.82, 0.92, 0.85)
	csb.set_border_width_all(2)
	csb.set_corner_radius_all(8)
	card.add_theme_stylebox_override("panel", csb)
	_jump_blocker.add_child(card)

	_jump_panel_tex = TextureRect.new()
	_jump_panel_tex.name = "JumpBgTex"
	_jump_panel_tex.set_anchors_preset(Control.PRESET_FULL_RECT)
	_jump_panel_tex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_jump_panel_tex.stretch_mode = TextureRect.STRETCH_SCALE
	_jump_panel_tex.modulate = Color(1.0, 1.0, 1.0, 0.35)
	_jump_panel_tex.mouse_filter = Control.MOUSE_FILTER_IGNORE
	card.add_child(_jump_panel_tex)

	var msg := Label.new()
	msg.name = "JumpPromptLabel"
	msg.text = "要跳转到下一个选项吗？"
	msg.position = Vector2(20.0, 28.0)
	msg.size = Vector2(360.0, 38.0)
	msg.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	msg.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	msg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		msg.add_theme_font_override("font", _font)
	msg.add_theme_font_size_override("font_size", 21)
	msg.add_theme_color_override("font_color", Color(0.98, 0.98, 1.0, 1.0))
	card.add_child(msg)

	_jump_yes_btn = _make_modal_btn("JumpYesBtn", "是 (Yes)", Vector2(56.0, 90.0), Vector2(128.0, 42.0))
	_jump_yes_btn.gui_input.connect(_on_jump_answer_gui_input.bind(true))
	card.add_child(_jump_yes_btn)

	_jump_no_btn = _make_modal_btn("JumpNoBtn", "否 (No)", Vector2(216.0, 90.0), Vector2(128.0, 42.0))
	_jump_no_btn.gui_input.connect(_on_jump_answer_gui_input.bind(false))
	card.add_child(_jump_no_btn)

	_jump_checkbox = CheckBox.new()
	_jump_checkbox.name = "JumpSkipConfirmCheck"
	_jump_checkbox.text = "下次不再显示此确认"
	_jump_checkbox.position = Vector2(96.0, 156.0)
	_jump_checkbox.size = Vector2(220.0, 32.0)
	_jump_checkbox.mouse_filter = Control.MOUSE_FILTER_STOP
	_jump_checkbox.focus_mode = Control.FOCUS_NONE
	if _font != null:
		_jump_checkbox.add_theme_font_override("font", _font)
	_jump_checkbox.add_theme_font_size_override("font_size", 15)
	_jump_checkbox.add_theme_color_override("font_color", Color(0.88, 0.92, 0.98, 0.95))
	card.add_child(_jump_checkbox)


func _make_modal_btn(bname: String, txt: String, pos: Vector2, sz: Vector2) -> Button:
	var btn := Button.new()
	btn.name = bname
	btn.text = txt
	btn.position = pos
	btn.size = sz
	btn.mouse_filter = Control.MOUSE_FILTER_STOP
	btn.focus_mode = Control.FOCUS_NONE
	if _font != null:
		btn.add_theme_font_override("font", _font)
	btn.add_theme_font_size_override("font_size", 18)
	var sn := StyleBoxFlat.new()
	sn.bg_color = Color(0.15, 0.21, 0.34, 0.92)
	sn.border_color = Color(0.75, 0.82, 0.95, 0.80)
	sn.set_border_width_all(1)
	sn.set_corner_radius_all(5)
	var sh := sn.duplicate()
	sh.bg_color = Color(0.26, 0.36, 0.55, 0.96)
	sh.border_color = Color(1.0, 0.88, 0.45, 0.95)
	btn.add_theme_stylebox_override("normal", sn)
	btn.add_theme_stylebox_override("hover", sh)
	btn.add_theme_stylebox_override("pressed", sh)
	return btn


func _build_byoa_guide_ui() -> void:
	_byoa_blocker = Control.new()
	_byoa_blocker.name = "ByoaGuideOverlay"
	_byoa_blocker.mouse_filter = Control.MOUSE_FILTER_STOP
	_byoa_blocker.visible = false
	_byoa_blocker.gui_input.connect(func(ev: InputEvent) -> void:
		if ev is InputEventMouseButton or ev is InputEventScreenTouch:
			get_viewport().set_input_as_handled()
	)
	add_child(_byoa_blocker)
	_byoa_blocker.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var bg := ColorRect.new()
	bg.name = "ByoaBackdrop"
	bg.color = Color(0.05, 0.07, 0.11, 1.0)
	bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_byoa_blocker.add_child(bg)
	bg.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var card := Panel.new()
	card.name = "ByoaGuideCard"
	card.anchor_left = 0.5
	card.anchor_top = 0.5
	card.anchor_right = 0.5
	card.anchor_bottom = 0.5
	card.offset_left = -396.0
	card.offset_top = -246.0
	card.offset_right = 396.0
	card.offset_bottom = 246.0
	card.mouse_filter = Control.MOUSE_FILTER_STOP
	var csb := StyleBoxFlat.new()
	csb.bg_color = Color(0.08, 0.11, 0.17, 0.98)
	csb.border_color = Color(0.68, 0.78, 0.94, 0.80)
	csb.set_border_width_all(2)
	csb.set_corner_radius_all(12)
	card.add_theme_stylebox_override("panel", csb)
	_byoa_blocker.add_child(card)

	_byoa_title_lbl = Label.new()
	_byoa_title_lbl.name = "ByoaTitleLabel"
	_byoa_title_lbl.text = "《灰色的果实》首次启动 · 外置资产导入指引 (BYOA)"
	_byoa_title_lbl.position = Vector2(28.0, 20.0)
	_byoa_title_lbl.size = Vector2(736.0, 34.0)
	_byoa_title_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_byoa_title_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_byoa_title_lbl.add_theme_font_override("font", _font)
	_byoa_title_lbl.add_theme_font_size_override("font_size", 22)
	_byoa_title_lbl.add_theme_color_override("font_color", Color(1.0, 0.91, 0.56, 1.0))
	card.add_child(_byoa_title_lbl)

	_byoa_steps_lbl = Label.new()
	_byoa_steps_lbl.name = "ByoaStepsLabel"
	_byoa_steps_lbl.text = (
		"本应用采用壳肉分离架构（不含版权封包），请按以下步骤导入第一部游戏资产：\n"
		+ "1. 打开 iPhone / iPad 自带「文件」App → 浏览 →「我的 iPhone」→「灰色的果实」；\n"
		+ "2. 将电脑上的「果实」文件夹完整拷贝至此目录（支持 果实/、byoa/grisaia1/ 或根目录平铺，\n"
		+ "   需含 image.int、scene.int、bgm.int、se.int、UPDATE00/01.INT、config.int、fes.int、\n"
		+ "   uif_config.json 及 pcm_*.int 语音包，可选 movie/*.ogv 过场视频）；\n"
		+ "3. 拷贝完成后切回本应用将自动重新扫描，或点击下方按钮立即启动。"
	)
	_byoa_steps_lbl.position = Vector2(32.0, 62.0)
	_byoa_steps_lbl.size = Vector2(728.0, 146.0)
	_byoa_steps_lbl.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
	_byoa_steps_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_byoa_steps_lbl.add_theme_font_override("font", _font)
	_byoa_steps_lbl.add_theme_font_size_override("font_size", 15)
	_byoa_steps_lbl.add_theme_color_override("font_color", Color(0.92, 0.95, 1.0, 0.96))
	_byoa_steps_lbl.add_theme_constant_override("line_spacing", 4)
	card.add_child(_byoa_steps_lbl)

	var diag_box := Panel.new()
	diag_box.name = "ByoaDiagBox"
	diag_box.position = Vector2(32.0, 218.0)
	diag_box.size = Vector2(728.0, 190.0)
	diag_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var dsb := StyleBoxFlat.new()
	dsb.bg_color = Color(0.04, 0.06, 0.10, 0.92)
	dsb.border_color = Color(0.36, 0.46, 0.64, 0.72)
	dsb.set_border_width_all(1)
	dsb.set_corner_radius_all(8)
	diag_box.add_theme_stylebox_override("panel", dsb)
	card.add_child(diag_box)

	_byoa_progress_lbl = Label.new()
	_byoa_progress_lbl.name = "ByoaProgressLabel"
	_byoa_progress_lbl.position = Vector2(18.0, 12.0)
	_byoa_progress_lbl.size = Vector2(692.0, 28.0)
	_byoa_progress_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_byoa_progress_lbl.add_theme_font_override("font", _font)
	_byoa_progress_lbl.add_theme_font_size_override("font_size", 17)
	_byoa_progress_lbl.add_theme_color_override("font_color", Color(0.58, 0.88, 1.0, 1.0))
	diag_box.add_child(_byoa_progress_lbl)

	_byoa_path_lbl = Label.new()
	_byoa_path_lbl.name = "ByoaPathLabel"
	_byoa_path_lbl.position = Vector2(18.0, 44.0)
	_byoa_path_lbl.size = Vector2(692.0, 24.0)
	_byoa_path_lbl.clip_text = true
	_byoa_path_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_byoa_path_lbl.add_theme_font_override("font", _font)
	_byoa_path_lbl.add_theme_font_size_override("font_size", 13)
	_byoa_path_lbl.add_theme_color_override("font_color", Color(0.70, 0.76, 0.86, 0.92))
	diag_box.add_child(_byoa_path_lbl)

	_byoa_missing_lbl = Label.new()
	_byoa_missing_lbl.name = "ByoaMissingLabel"
	_byoa_missing_lbl.position = Vector2(18.0, 72.0)
	_byoa_missing_lbl.size = Vector2(692.0, 108.0)
	_byoa_missing_lbl.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
	_byoa_missing_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_byoa_missing_lbl.add_theme_font_override("font", _font)
	_byoa_missing_lbl.add_theme_font_size_override("font_size", 14)
	_byoa_missing_lbl.add_theme_color_override("font_color", Color(1.0, 0.72, 0.56, 1.0))
	_byoa_missing_lbl.add_theme_constant_override("line_spacing", 3)
	diag_box.add_child(_byoa_missing_lbl)

	_byoa_rescan_btn = _make_modal_btn("ByoaRescanBtn", "重新扫描并启动", Vector2(276.0, 424.0), Vector2(240.0, 48.0))
	_byoa_rescan_btn.gui_input.connect(_on_byoa_rescan_btn_gui_input)
	card.add_child(_byoa_rescan_btn)


func _on_byoa_rescan_btn_gui_input(event: InputEvent) -> void:
	var clicked := false
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.button_index == MOUSE_BUTTON_LEFT and mb.pressed:
			clicked = true
	elif event is InputEventScreenTouch:
		if (event as InputEventScreenTouch).pressed:
			clicked = true
	if clicked:
		get_viewport().set_input_as_handled()
		byoa_rescan_requested.emit()


func show_byoa_guide(report: Dictionary) -> void:
	_byoa_last_report = report.duplicate(true)
	var profile_id := str(report.get("profile", "grisaia1")).strip_edges().to_lower()
	var found_pkgs := int(report.get("found_core_count", 0))
	var total_pkgs := int(report.get("total_core_count", 16))
	var pcm_found := int(report.get("pcm_found_count", 0))
	var pcm_total := int(report.get("pcm_expected_count", 8))
	var has_uif := bool(report.get("has_uif", false))
	var has_evb := bool(report.get("has_evb", false))
	var ogv_found := int(report.get("ogv_found_count", 0))
	var ogv_total := int(report.get("ogv_expected_count", 0))
	var scanned_dir := str(report.get("scanned_dir", ""))
	var missing_arr: Array = report.get("missing_files", [])

	if profile_id == "grisaia2":
		if _byoa_title_lbl != null:
			_byoa_title_lbl.text = "《灰色的迷宫》首次启动 · 外置资产导入指引 (BYOA)"
		if _byoa_steps_lbl != null:
			_byoa_steps_lbl.text = (
				"本应用采用壳肉分离架构（不含版权封包），请按以下步骤导入第二部游戏资产：\n"
				+ "1. 打开 iPhone / iPad 自带「文件」App → 浏览 →「我的 iPhone」→「灰色的迷宫」；\n"
				+ "2. 将电脑上的「迷宫」文件夹完整拷贝至此目录（支持 迷宫/、byoa/grisaia2/ 或根目录平铺，\n"
				+ "   需含 image.int、scene.int、bgm.int、se.int、config.int、fes.int、Grisaia2_cn.cpk 及\n"
				+ "   完整 13 卷 pcm_a..m.int 语音包，可选 movie/*.ogv 8 条过场视频）；\n"
				+ "3. 拷贝完成后切回本应用将自动重新扫描，或点击下方按钮立即启动。"
			)
		_byoa_progress_lbl.text = "已识别 %d/%d 核心包 | Grisaia2_cn.cpk：%s | 语音包：%d/%d | 影片：%d/%d" % [
			found_pkgs,
			total_pkgs,
			"已就绪" if has_evb else "缺失",
			pcm_found,
			pcm_total,
			ogv_found,
			ogv_total,
		]
	elif profile_id == "grisaia3":
		var has_dual_img := bool(report.get("has_dual_image", false))
		if _byoa_title_lbl != null:
			_byoa_title_lbl.text = "《灰色的乐园》首次启动 · 外置资产导入指引 (BYOA)"
		if _byoa_steps_lbl != null:
			_byoa_steps_lbl.text = (
				"本应用采用壳肉分离架构（不含版权封包），请按以下步骤导入第三部游戏资产：\n"
				+ "1. 打开 iPhone / iPad 自带「文件」App → 浏览 →「我的 iPhone」→「灰色的乐园」；\n"
				+ "2. 将电脑上的「乐园」文件夹完整拷贝至此目录（支持 乐园/、byoa/grisaia3/ 或根目录平铺，\n"
				+ "   需含 image.lst、image00.int、image01.int、scene.int、bgm.int、se.int、config.int、fes.int 及\n"
				+ "   完整 12 卷 pcm_a..l.int 语音包，可选 movie/*.ogv 17 条过场与演出视频）；\n"
				+ "3. 拷贝完成后切回本应用将自动重新扫描，或点击下方按钮立即启动。"
			)
		_byoa_progress_lbl.text = "已识别 %d/%d 核心包 | 双卷图包：%s | 语音包：%d/%d | 影片：%d/%d" % [
			found_pkgs,
			total_pkgs,
			"已就绪" if has_dual_img else "缺失",
			pcm_found,
			pcm_total,
			ogv_found,
			ogv_total,
		]
	else:
		if _byoa_title_lbl != null:
			_byoa_title_lbl.text = "《灰色的果实》首次启动 · 外置资产导入指引 (BYOA)"
		if _byoa_steps_lbl != null:
			_byoa_steps_lbl.text = (
				"本应用采用壳肉分离架构（不含版权封包），请按以下步骤导入第一部游戏资产：\n"
				+ "1. 打开 iPhone / iPad 自带「文件」App → 浏览 →「我的 iPhone」→「灰色的果实」；\n"
				+ "2. 将电脑上的「果实」文件夹完整拷贝至此目录（支持 果实/、byoa/grisaia1/ 或根目录平铺，\n"
				+ "   需含 image.int、scene.int、bgm.int、se.int、UPDATE00/01.INT、config.int、fes.int、\n"
				+ "   uif_config.json 及 pcm_*.int 语音包，可选 movie/*.ogv 过场视频）；\n"
				+ "3. 拷贝完成后切回本应用将自动重新扫描，或点击下方按钮立即启动。"
			)
		_byoa_progress_lbl.text = "已识别 %d/%d 个核心封包 | uif_config.json：%s | 语音包：%d/%d" % [
			found_pkgs,
			total_pkgs,
			"已就绪" if has_uif else "缺失",
			pcm_found,
			pcm_total,
		]
	_byoa_path_lbl.text = "当前检测路径：%s" % (scanned_dir if not scanned_dir.is_empty() else "Documents/（空目录）")
	if missing_arr.is_empty():
		_byoa_missing_lbl.text = "核心资产已齐备，正在启动引擎..."
		_byoa_missing_lbl.add_theme_color_override("font_color", Color(0.56, 0.96, 0.68, 1.0))
	else:
		var joined := "、".join(PackedStringArray(missing_arr))
		_byoa_missing_lbl.text = "缺少：%s" % joined
		_byoa_missing_lbl.add_theme_color_override("font_color", Color(1.0, 0.72, 0.56, 1.0))

	_byoa_blocker.visible = true


func hide_byoa_guide() -> void:
	if _byoa_blocker != null:
		_byoa_blocker.visible = false


func is_byoa_guide_visible() -> bool:
	return _byoa_blocker != null and _byoa_blocker.visible


func get_byoa_guide_debug_state() -> Dictionary:
	return {
		"visible": is_byoa_guide_visible(),
		"progress_text": _byoa_progress_lbl.text if _byoa_progress_lbl != null else "",
		"path_text": _byoa_path_lbl.text if _byoa_path_lbl != null else "",
		"missing_text": _byoa_missing_lbl.text if _byoa_missing_lbl != null else "",
		"rescan_btn_rect": _byoa_rescan_btn.get_global_rect() if _byoa_rescan_btn != null and is_byoa_guide_visible() else Rect2(),
		"report": _byoa_last_report.duplicate(true),
	}


func _build_toast_ui() -> void:
	_toast_panel = PanelContainer.new()
	_toast_panel.name = "ToastPanel"
	_toast_panel.anchor_left = 0.5
	_toast_panel.anchor_top = 1.0
	_toast_panel.anchor_right = 0.5
	_toast_panel.anchor_bottom = 1.0
	_toast_panel.offset_left = -220.0
	_toast_panel.offset_top = -102.0
	_toast_panel.offset_right = 220.0
	_toast_panel.offset_bottom = -64.0
	_toast_panel.custom_minimum_size = Vector2(400.0, 38.0)
	_toast_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_toast_panel.visible = false
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.06, 0.08, 0.13, 0.88)
	sb.border_color = Color(0.85, 0.90, 1.0, 0.65)
	sb.set_border_width_all(1)
	sb.set_corner_radius_all(6)
	sb.content_margin_left = 14
	sb.content_margin_right = 14
	sb.content_margin_top = 6
	sb.content_margin_bottom = 6
	_toast_panel.add_theme_stylebox_override("panel", sb)
	add_child(_toast_panel)

	_toast_label = Label.new()
	_toast_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_toast_label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_toast_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_toast_label.add_theme_font_override("font", _font)
	_toast_label.add_theme_font_size_override("font_size", 16)
	_toast_label.add_theme_color_override("font_color", Color(1.0, 0.97, 0.88, 1.0))
	_toast_panel.add_child(_toast_label)


func setup(runtime_node: Node, logical_w: int = 1024, logical_h: int = 576, audio_mgr: Node = null) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_logical_size = Vector2(float(maxi(logical_w, 320)), float(maxi(logical_h, 180)))
	_profile_meta = _runtime.call("get_profile_metadata") if (_runtime != null and _runtime.has_method("get_profile_metadata")) else {}
	_rebuild_intro_slides_from_profile()
	_relayout_title_for_viewport()
	_load_vfs_title_and_modal_assets()
	if scenario_select_panel != null:
		scenario_select_panel.setup(runtime_node, logical_w, logical_h, audio_mgr)
	if short_story_panel != null:
		short_story_panel.setup(runtime_node, logical_w, logical_h, audio_mgr)
	if g3_start_select_panel != null:
		g3_start_select_panel.setup(runtime_node, logical_w, logical_h, audio_mgr)
	if g3_dave_select_panel != null:
		g3_dave_select_panel.setup(runtime_node, logical_w, logical_h, audio_mgr)
	if save_load_panel != null:
		save_load_panel.setup(runtime_node, audio_mgr, logical_w, logical_h)
	if config_panel != null:
		config_panel.setup(runtime_node, audio_mgr, logical_w, logical_h)
	if log_panel != null:
		log_panel.setup(runtime_node, audio_mgr, logical_w, logical_h)
	if extra_panel != null:
		extra_panel.setup(runtime_node, audio_mgr, logical_w, logical_h)
	refresh_title_buttons()


func _rebuild_intro_slides_from_profile() -> void:
	_intro_slides.clear()
	var assets_var: Variant = _profile_meta.get("splash_assets", PackedStringArray())
	if assets_var is PackedStringArray and not (assets_var as PackedStringArray).is_empty():
		var arr: PackedStringArray = assets_var
		for i in range(arr.size()):
			var aname := str(arr[i]).strip_edges()
			if aname.is_empty():
				continue
			var hold := 1.4 if aname.begins_with("caution") else 1.1
			var lbl := aname.to_upper()
			if aname == "fwlogo" or aname == "logo" or aname == "sys_fwlogo":
				lbl = "Frontwing"
			elif aname == "10thlogo":
				lbl = "Frontwing 10th Anniversary"
			elif aname == "caution1":
				lbl = "18+ Caution"
			elif aname == "caution2":
				lbl = "Caution"
			_intro_slides.append({"asset": aname, "entry": 0, "hold_sec": hold, "label": lbl})
	if _intro_slides.is_empty():
		for s in DEFAULT_INTRO_SLIDES:
			_intro_slides.append((s as Dictionary).duplicate())


func refresh_title_buttons() -> void:
	if _runtime == null or not _runtime.has_method("get_vm_state"):
		return
	var st: Dictionary = _runtime.call("get_vm_state")
	var extra_ok := bool(st.get("extra_unlocked", false))
	var preview := bool(st.get("preview_unlock_all", false))
	if _title_buttons.has("extra"):
		var btn: Button = _title_buttons["extra"]
		if preview:
			btn.text = "信息 / 鉴赏 (预览已解锁)"
			btn.modulate = Color(1.0, 1.0, 1.0, 1.0)
		elif extra_ok:
			btn.text = "信息 / 鉴赏"
			btn.modulate = Color(1.0, 1.0, 1.0, 1.0)
		else:
			btn.text = "信息 / 鉴赏 (未解锁)"
			btn.modulate = Color(0.74, 0.78, 0.84, 0.90)


func _relayout_title_for_viewport() -> void:
	if _title_vbox == null:
		return
	var use_720p := _logical_size.x >= 1280.0
	if use_720p:
		_title_vbox.scale = Vector2.ONE
		_title_vbox.size = Vector2(360.0, 260.0)
		_title_vbox.position = Vector2((_logical_size.x - 360.0) * 0.5, 412.0)
		_title_vbox.add_theme_constant_override("separation", 8)
		for btn in _title_buttons.values():
			var b: Button = btn
			b.custom_minimum_size = Vector2(360.0, 44.0)
			b.add_theme_font_size_override("font_size", 22)
	else:
		var ui_scale := minf(_logical_size.x / 1024.0, _logical_size.y / 576.0)
		_title_vbox.scale = Vector2(ui_scale, ui_scale)
		_title_vbox.size = Vector2(300.0, 212.0)
		var scaled_w := 300.0 * ui_scale
		_title_vbox.position = Vector2((_logical_size.x - scaled_w) * 0.5, _logical_size.y * (326.0 / 576.0))
		_title_vbox.add_theme_constant_override("separation", 6)
		for btn in _title_buttons.values():
			var b: Button = btn
			b.custom_minimum_size = Vector2(300.0, 36.0)
			b.add_theme_font_size_override("font_size", 20)


func _load_vfs_title_and_modal_assets() -> void:
	if _runtime == null or not _runtime.has_method("load_ui_hg3_entry"):
		return
	for tr in _title_bg_layers:
		tr.texture = null
		tr.visible = false

	# 按 GameProfile 动态加载标题贴图（G1/G2: title.hg3；G3: sys_title.hg3 + 动态底图 10..=13）
	var title_asset := str(_profile_meta.get("title_hg3_asset", "title")).strip_edges()
	if title_asset.is_empty():
		title_asset = "title"
	var has_dyn_bg := bool(_profile_meta.get("has_dynamic_title_bg", false))
	var entries_var: Variant = _profile_meta.get("title_bg_entries", PackedInt32Array([0, 1, 2, 3, 4, 5]))
	var entries: PackedInt32Array = entries_var if (entries_var is PackedInt32Array and not (entries_var as PackedInt32Array).is_empty()) else PackedInt32Array([0, 1, 2, 3, 4, 5])
	for idx in range(mini(entries.size(), _title_bg_layers.size())):
		var eid := int(entries[idx])
		if idx == 0 and has_dyn_bg and _runtime.has_method("resolve_g3_title_bg_entry"):
			eid = int(_runtime.call("resolve_g3_title_bg_entry"))
		if idx == 0:
			_title_active_bg_entry = eid
		var res: Dictionary = _runtime.call("load_ui_hg3_entry", title_asset, eid)
		if bool(res.get("ok", false)):
			var tex: Texture2D = res.get("texture", null)
			if tex != null:
				var cw := maxf(float(res.get("canvas_w", _logical_size.x)), 1.0)
				var ch := maxf(float(res.get("canvas_h", _logical_size.y)), 1.0)
				var sx := _logical_size.x / cw
				var sy := _logical_size.y / ch
				var layer_rect := _title_bg_layers[idx]
				layer_rect.texture = tex
				layer_rect.position = Vector2(float(res.get("offset_x", 0)) * sx, float(res.get("offset_y", 0)) * sy)
				layer_rect.size = Vector2(float(res.get("width", cw)) * sx, float(res.get("height", ch)) * sy)
				layer_rect.visible = true

	var j_res: Dictionary = _runtime.call("load_ui_hg3_entry", "conf_jump", 1)
	if bool(j_res.get("ok", false)):
		var jtex: Texture2D = j_res.get("texture", null)
		if jtex != null:
			_jump_panel_tex.texture = jtex


## 启动 Profile 化启动图序列（G1: fwlogo -> 10thlogo -> caution1；G2: logo -> caution1 -> caution2）。
func start_intro_sequence() -> void:
	hide_title()
	hide_jump_confirm()
	if _intro_slides.is_empty():
		_rebuild_intro_slides_from_profile()
	_intro_root.visible = true
	_intro_active = true
	_intro_index = -1
	if _audio_mgr != null and _audio_mgr.has_method("play_sysvoice_event"):
		_audio_mgr.call("play_sysvoice_event", "logo")
	_advance_intro_slide()


func _advance_intro_slide() -> void:
	if _intro_tween != null and _intro_tween.is_valid():
		_intro_tween.kill()
		_intro_tween = null

	_intro_index += 1
	if _intro_index >= _intro_slides.size():
		finish_intro_immediately()
		return

	var slide: Dictionary = _intro_slides[_intro_index]
	var tex: Texture2D = null
	if _runtime != null and _runtime.has_method("load_ui_hg3_entry"):
		var res: Dictionary = _runtime.call("load_ui_hg3_entry", str(slide["asset"]), int(slide["entry"]))
		if bool(res.get("ok", false)):
			tex = res.get("texture", null)

	_intro_tex.texture = tex
	_intro_tex.modulate.a = 0.0
	if tex == null:
		_intro_fallback_label.text = str(slide["label"])
		_intro_fallback_label.visible = true
		_intro_fallback_label.modulate.a = 0.0
	else:
		_intro_fallback_label.visible = false

	var target_node: Control = _intro_tex if tex != null else _intro_fallback_label
	_intro_tween = create_tween()
	_intro_tween.tween_property(target_node, "modulate:a", 1.0, 0.30)
	_intro_tween.tween_interval(float(slide["hold_sec"]))
	_intro_tween.tween_property(target_node, "modulate:a", 0.0, 0.25)
	_intro_tween.tween_callback(_advance_intro_slide)


func skip_current_intro_slide() -> void:
	if _intro_active:
		_advance_intro_slide()


func finish_intro_immediately() -> void:
	var was_active := _intro_active
	if _intro_tween != null and _intro_tween.is_valid():
		_intro_tween.kill()
	_intro_tween = null
	_intro_active = false
	_intro_root.visible = false
	_intro_tex.texture = null
	if was_active:
		intro_completed.emit()


func cancel_intro_silently() -> void:
	if _intro_tween != null and _intro_tween.is_valid():
		_intro_tween.kill()
	_intro_tween = null
	_intro_active = false
	_intro_root.visible = false
	_intro_tex.texture = null


func _on_intro_gui_input(event: InputEvent) -> void:
	if not _intro_active:
		return
	var clicked := false
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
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
		_advance_intro_slide()


func show_title() -> void:
	_intro_active = false
	_intro_root.visible = false
	hide_jump_confirm()
	hide_generic_confirm()
	close_all_meta_panels()
	if bool(_profile_meta.get("has_dynamic_title_bg", false)):
		_load_vfs_title_and_modal_assets()
	refresh_title_buttons()
	_title_root.visible = true


func close_all_meta_panels() -> void:
	if scenario_select_panel != null and scenario_select_panel.visible:
		scenario_select_panel.close_panel()
	if short_story_panel != null and short_story_panel.visible:
		short_story_panel.close_panel()
	if g3_start_select_panel != null and g3_start_select_panel.visible:
		g3_start_select_panel.close_panel()
	if g3_dave_select_panel != null and g3_dave_select_panel.visible:
		g3_dave_select_panel.close_panel()
	if save_load_panel != null and save_load_panel.visible:
		save_load_panel.close_panel()
	if config_panel != null and config_panel.visible:
		config_panel.close_panel()
	if log_panel != null and log_panel.visible:
		log_panel.close_panel()
	if extra_panel != null and extra_panel.visible:
		extra_panel.close_panel()


func show_generic_confirm(
	action_tag: String,
	title_txt: String,
	msg_txt: String,
	yes_label: String = "确认 (Yes)",
	no_label: String = "取消 (No)",
	alt_label: String = ""
) -> void:
	_confirm_action_tag = action_tag
	_confirm_title_lbl.text = title_txt
	_confirm_msg_lbl.text = msg_txt
	_confirm_yes_btn.text = yes_label
	_confirm_no_btn.text = no_label
	if alt_label.is_empty():
		_confirm_alt_btn.visible = false
		_confirm_yes_btn.position = Vector2(78.0, 146.0)
		_confirm_yes_btn.size = Vector2(138.0, 42.0)
		_confirm_no_btn.position = Vector2(264.0, 146.0)
		_confirm_no_btn.size = Vector2(138.0, 42.0)
	else:
		_confirm_alt_btn.text = alt_label
		_confirm_alt_btn.visible = true
		_confirm_yes_btn.position = Vector2(36.0, 146.0)
		_confirm_yes_btn.size = Vector2(128.0, 42.0)
		_confirm_alt_btn.position = Vector2(176.0, 146.0)
		_confirm_alt_btn.size = Vector2(128.0, 42.0)
		_confirm_no_btn.position = Vector2(316.0, 146.0)
		_confirm_no_btn.size = Vector2(128.0, 42.0)
	_confirm_blocker.visible = true


func hide_generic_confirm() -> void:
	if _confirm_blocker != null:
		_confirm_blocker.visible = false
	_confirm_action_tag = ""


func is_generic_confirm_visible() -> bool:
	return _confirm_blocker != null and _confirm_blocker.visible


func _on_generic_confirm_btn(event: InputEvent, choice: String) -> void:
	var clicked := false
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.button_index == MOUSE_BUTTON_LEFT and mb.pressed:
			clicked = true
	elif event is InputEventScreenTouch:
		if (event as InputEventScreenTouch).pressed:
			clicked = true
	if clicked:
		get_viewport().set_input_as_handled()
		var tag := _confirm_action_tag
		hide_generic_confirm()
		generic_confirm_answered.emit(tag, choice)


func hide_title() -> void:
	_title_root.visible = false


func is_title_visible() -> bool:
	return _title_root != null and _title_root.visible


func is_intro_visible() -> bool:
	return _intro_active and _intro_root != null and _intro_root.visible


func _on_title_btn_gui_input(event: InputEvent, action_id: String) -> void:
	var clicked := false
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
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
		title_action_requested.emit(action_id)


func show_jump_confirm(initial_skip_checked: bool) -> void:
	_jump_checkbox.button_pressed = initial_skip_checked
	_jump_blocker.visible = true


func hide_jump_confirm() -> void:
	if _jump_blocker != null:
		_jump_blocker.visible = false


func is_jump_confirm_visible() -> bool:
	return _jump_blocker != null and _jump_blocker.visible


func _on_jump_answer_gui_input(event: InputEvent, confirmed: bool) -> void:
	var clicked := false
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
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
		var skip_next := _jump_checkbox.button_pressed
		hide_jump_confirm()
		jump_confirm_answered.emit(confirmed, skip_next)


func show_toast(msg: String, duration_sec: float = 1.8) -> void:
	if _toast_tween != null and _toast_tween.is_valid():
		_toast_tween.kill()
	_toast_label.text = msg
	_toast_panel.modulate.a = 1.0
	_toast_panel.visible = true
	_toast_tween = create_tween()
	_toast_tween.tween_interval(duration_sec)
	_toast_tween.tween_property(_toast_panel, "modulate:a", 0.0, 0.30)
	_toast_tween.tween_callback(func() -> void: _toast_panel.visible = false)


func hide_toast() -> void:
	if _toast_tween != null and _toast_tween.is_valid():
		_toast_tween.kill()
	if _toast_panel != null:
		_toast_panel.visible = false
		_toast_panel.modulate.a = 0.0


func is_any_blocking_modal_open() -> bool:
	return (
		is_byoa_guide_visible()
		or is_intro_visible()
		or is_title_visible()
		or is_jump_confirm_visible()
		or is_generic_confirm_visible()
		or (scenario_select_panel != null and scenario_select_panel.visible)
		or (short_story_panel != null and short_story_panel.visible)
		or (g3_start_select_panel != null and g3_start_select_panel.visible)
		or (g3_dave_select_panel != null and g3_dave_select_panel.visible)
		or (save_load_panel != null and save_load_panel.visible)
		or (config_panel != null and config_panel.visible)
		or (log_panel != null and log_panel.visible)
		or (extra_panel != null and extra_panel.visible)
	)


func is_meta_panel_open() -> bool:
	return (
		(scenario_select_panel != null and scenario_select_panel.visible)
		or (short_story_panel != null and short_story_panel.visible)
		or (g3_start_select_panel != null and g3_start_select_panel.visible)
		or (g3_dave_select_panel != null and g3_dave_select_panel.visible)
		or (save_load_panel != null and save_load_panel.visible)
		or (config_panel != null and config_panel.visible)
		or (log_panel != null and log_panel.visible)
		or (extra_panel != null and extra_panel.visible)
		or is_generic_confirm_visible()
		or is_jump_confirm_visible()
	)


func is_any_visual_overlay_open() -> bool:
	return is_any_blocking_modal_open() or (_toast_panel != null and _toast_panel.visible)


func get_title_button_global_rect(action_id: String) -> Rect2:
	if _title_buttons.has(action_id) and is_title_visible():
		var btn: Button = _title_buttons[action_id]
		return btn.get_global_rect()
	return Rect2()


func get_jump_button_global_rect(is_yes: bool) -> Rect2:
	if not is_jump_confirm_visible():
		return Rect2()
	return _jump_yes_btn.get_global_rect() if is_yes else _jump_no_btn.get_global_rect()


func get_intro_slide_index() -> int:
	return _intro_index


func get_intro_slide_assets() -> PackedStringArray:
	var out := PackedStringArray()
	for s in _intro_slides:
		out.append(str(s.get("asset", "")))
	return out


func get_title_loaded_layer_count() -> int:
	var cnt := 0
	for tr in _title_bg_layers:
		if tr.visible and tr.texture != null:
			cnt += 1
	return cnt


func get_title_active_bg_entry() -> int:
	return _title_active_bg_entry


func _exit_tree() -> void:
	for tr in _title_bg_layers:
		tr.texture = null
	if _intro_tex != null:
		_intro_tex.texture = null
	if _jump_panel_tex != null:
		_jump_panel_tex.texture = null
