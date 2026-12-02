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
const DAVE_OPTION_COUNT := 6
const DAVE_BG_ENTRIES := [0, 1, 2, 4, 5, 6]
const DAVE_CHAR_ENTRY := 501
const DAVE_TITLE_ENTRY_BASE := 300
const DAVE_TELOP_ENTRY_BASE := 400
const DAVE_TELOP_COUNT := 10
const DAVE_FALLBACK_TITLES := [
	"频道 01：天使们的蜜月",
	"频道 02：春寺由梨亚的诱惑",
	"频道 03：千鹤路线 A",
	"频道 04：千鹤路线 B",
	"频道 05：上司的秘书",
	"频道 06：另外一个高明的方法",
]
const SKIP_DEBOUNCE_MS := 300

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _logical_size := Vector2(1024.0, 576.0)

# 分支选项层
var _choice_blocker: Control = null
var _choice_vbox: VBoxContainer = null
var _choice_buttons: Array[Button] = []
var _active_choice_seq: int = -1
var _choice_submitting: bool = false
var _choice_tex_normal: Texture2D = null
var _choice_tex_hover: Texture2D = null

# 第二部戴夫频道图形选择层（拦截 choice_fes == "dave_select"，全静态预建 0 add_child）
var _dave_blocker: Control = null
var _dave_stage: Control = null
var _dave_bg_layers: Array[TextureRect] = []
var _dave_title_rect: TextureRect = null # 300..305 EVB 汉化紫框频道标题（默认第 0 项，悬停切换）
var _dave_title_metas: Array[Dictionary] = [] # [{tex, pos, size}]
var _dave_active_title_idx: int = 0
var _dave_telop_rect: TextureRect = null # 400..409 EVB 汉化顶部字幕条
var _dave_telop_idx: int = 0
var _dave_char_rect: TextureRect = null # 501 戴夫立绘（原版 PRI 50751，位于按钮之上，MOUSE_FILTER_IGNORE）
var _dave_opt_slots: Array[Dictionary] = [] # 6 频道卡片 + $716 bit 0..5 通关勾标
var _dave_switch_slots: Array[Dictionary] = [] # 2 个 $1001 切换按钮（0=dav02 / 1=dav01）
var _dave_status_lbl: Label = null
var _dave_active: bool = false
var _dave_var_1001: int = 0
var _dave_var_716: int = 0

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
var _ec_style: String = "grisaia12"
var _ec_last_style: String = "grisaia12"
var _ec_kind: String = ""
var _ec_asset_name: String = "eyecatch"
var _ec_canvas_size := Vector2(1024.0, 576.0)
var _ec_hamon_max_frame: int = 25
var _ec_bgi1_entry: int = 1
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
	_build_dave_select_ui()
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


func _build_dave_select_ui() -> void:
	_dave_blocker = Control.new()
	_dave_blocker.name = "DaveSelectBlocker"
	_dave_blocker.mouse_filter = Control.MOUSE_FILTER_STOP
	_dave_blocker.visible = false
	_dave_blocker.gui_input.connect(func(ev: InputEvent) -> void:
		if ev is InputEventMouseButton or ev is InputEventScreenTouch:
			get_viewport().set_input_as_handled()
	)
	add_child(_dave_blocker)
	_dave_blocker.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var dim := ColorRect.new()
	dim.name = "DaveDim"
	dim.color = Color(0.04, 0.05, 0.09, 0.92)
	dim.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_dave_blocker.add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_dave_stage = Control.new()
	_dave_stage.name = "DaveSelectStage"
	_dave_stage.position = Vector2.ZERO
	_dave_stage.size = Vector2(1024.0, 576.0)
	_dave_stage.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_dave_blocker.add_child(_dave_stage)

	# 1. 6 层底图（dave_select.hg3: 0, 1, 2, 4, 5, 6；501 戴夫立绘按原版 PRI 50751 置于所有选项按钮之后）
	for i in range(DAVE_BG_ENTRIES.size()):
		var bg := _make_ec_rect("DaveBg_%d" % i)
		_dave_stage.add_child(bg)
		_dave_bg_layers.append(bg)

	# 1.5 EVB 已汉化紫框频道标题（entry 300..305，落在 entry 4 紫色横幅内，默认显示第 0 项，悬停切换）
	_dave_title_rect = _make_ec_rect("DaveTitleTex")
	_dave_stage.add_child(_dave_title_rect)
	_dave_title_metas.clear()
	for i in range(DAVE_OPTION_COUNT):
		_dave_title_metas.append({"tex": null, "pos": Vector2.ZERO, "size": Vector2.ZERO})

	# 2. 6 个戴夫频道图形按钮 + $716 通关勾标（200..205 / 210..215 / 220..225）
	for i in range(DAVE_OPTION_COUNT):
		var col := i % 3
		var row := int(i / 3)
		var btn := TextureButton.new()
		btn.name = "DaveOptionBtn_%d" % i
		btn.position = Vector2(56.0 + float(col) * 310.0, 118.0 + float(row) * 168.0)
		btn.size = Vector2(292.0, 148.0)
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
		var fsb := StyleBoxFlat.new()
		fsb.bg_color = Color(0.11, 0.15, 0.24, 0.90)
		fsb.border_color = Color(0.75, 0.84, 0.98, 0.72)
		fsb.set_border_width_all(1)
		fsb.set_corner_radius_all(6)
		fp.add_theme_stylebox_override("panel", fsb)
		btn.add_child(fp)

		var flbl := Label.new()
		flbl.name = "FallbackLabel"
		flbl.text = DAVE_FALLBACK_TITLES[i]
		flbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		flbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		flbl.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
		flbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		flbl.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		if _font != null:
			flbl.add_theme_font_override("font", _font)
		flbl.add_theme_font_size_override("font_size", 16)
		flbl.add_theme_color_override("font_color", Color(0.98, 0.98, 1.0, 1.0))
		btn.add_child(flbl)

		btn.mouse_entered.connect(_on_dave_opt_hover.bind(i, true))
		btn.mouse_exited.connect(_on_dave_opt_hover.bind(i, false))
		btn.gui_input.connect(_on_dave_opt_gui_input.bind(i))
		_dave_stage.add_child(btn)

		# 通关勾标独立挂在 stage 上，严格按 dave_select.hg3 220..225 原盘绝对坐标叠加
		var clear_icon := _make_ec_rect("DaveClearIcon_%d" % i)
		_dave_stage.add_child(clear_icon)

		var clear_fallback := Label.new()
		clear_fallback.name = "DaveClearBadge_%d" % i
		clear_fallback.text = "✓ 已通关"
		clear_fallback.position = Vector2(btn.size.x - 76.0, 6.0)
		clear_fallback.size = Vector2(70.0, 22.0)
		clear_fallback.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		clear_fallback.visible = false
		clear_fallback.mouse_filter = Control.MOUSE_FILTER_IGNORE
		if _font != null:
			clear_fallback.add_theme_font_override("font", _font)
		clear_fallback.add_theme_font_size_override("font_size", 12)
		clear_fallback.add_theme_color_override("font_color", Color(0.55, 1.0, 0.65, 1.0))
		clear_fallback.add_theme_color_override("font_outline_color", Color(0.03, 0.08, 0.05, 0.95))
		clear_fallback.add_theme_constant_override("outline_size", 3)
		btn.add_child(clear_fallback)

		_dave_opt_slots.append({
			"idx": i,
			"btn": btn,
			"visual": vis,
			"fallback_panel": fp,
			"fallback_label": flbl,
			"clear_icon": clear_icon,
			"clear_fallback": clear_fallback,
			"tex_n": null,
			"tex_h": null,
			"has_tex": false,
			"has_clear_tex": false,
			"hovered": false,
			"cleared": false,
		})

	# 3. 2 个 $1001 戴夫双语音/开场模式开关按钮（100/110 -> $1001=0, 101/111 -> $1001=1）
	var sw_labels := ["戴夫语音 A ($1001=0)", "戴夫语音 B ($1001=1)"]
	for sidx in range(2):
		var sbtn := TextureButton.new()
		sbtn.name = "DaveSwitchBtn_%d" % sidx
		sbtn.position = Vector2(280.0 + float(sidx) * 240.0, 496.0)
		sbtn.size = Vector2(220.0, 42.0)
		sbtn.ignore_texture_size = true
		sbtn.clip_contents = false
		sbtn.mouse_filter = Control.MOUSE_FILTER_STOP
		sbtn.focus_mode = Control.FOCUS_NONE

		var svis := TextureRect.new()
		svis.name = "VisualTex"
		svis.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		svis.stretch_mode = TextureRect.STRETCH_SCALE
		svis.mouse_filter = Control.MOUSE_FILTER_IGNORE
		svis.set_anchors_preset(Control.PRESET_TOP_LEFT)
		svis.position = Vector2.ZERO
		svis.size = Vector2(24.0, 11.0)
		sbtn.add_child(svis)

		var sfp := Panel.new()
		sfp.name = "FallbackPanel"
		sfp.mouse_filter = Control.MOUSE_FILTER_IGNORE
		sfp.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		var ssb := StyleBoxFlat.new()
		ssb.bg_color = Color(0.12, 0.16, 0.26, 0.90)
		ssb.border_color = Color(0.70, 0.80, 0.96, 0.72)
		ssb.set_border_width_all(1)
		ssb.set_corner_radius_all(5)
		sfp.add_theme_stylebox_override("panel", ssb)
		sbtn.add_child(sfp)

		var slbl := Label.new()
		slbl.name = "FallbackLabel"
		slbl.text = sw_labels[sidx]
		slbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		slbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		slbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
		slbl.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		if _font != null:
			slbl.add_theme_font_override("font", _font)
		slbl.add_theme_font_size_override("font_size", 14)
		slbl.add_theme_color_override("font_color", Color(0.98, 0.98, 1.0, 1.0))
		sbtn.add_child(slbl)

		sbtn.gui_input.connect(_on_dave_switch_gui_input.bind(sidx))
		_dave_stage.add_child(sbtn)

		_dave_switch_slots.append({
			"val": sidx,
			"entry_off": 100 + sidx,
			"entry_on": 110 + sidx,
			"btn": sbtn,
			"visual": svis,
			"fallback_panel": sfp,
			"fallback_label": slbl,
			"tex_off": null,
			"tex_on": null,
			"has_tex": false,
		})

	# 4. EVB 已汉化顶部字幕条（entry 400..409，原版 PRI 50750）
	_dave_telop_rect = _make_ec_rect("DaveTelopTex")
	_dave_stage.add_child(_dave_telop_rect)

	# 5. 戴夫立绘（entry 501，原版最高 PRI 50751，放在所有选项按钮之后并忽略鼠标，彻底消除右下卡片反盖右臂）
	_dave_char_rect = _make_ec_rect("DaveCharOverlay501")
	_dave_char_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_dave_stage.add_child(_dave_char_rect)

	# 6. 底部轻量状态条（避开顶部 400..409 字幕条与右侧戴夫立绘，紧靠 ON/OFF 开关右侧展示）
	_dave_status_lbl = Label.new()
	_dave_status_lbl.name = "DaveStatusLabel"
	_dave_status_lbl.position = Vector2(252.0, 524.0)
	_dave_status_lbl.size = Vector2(452.0, 24.0)
	_dave_status_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
	_dave_status_lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_dave_status_lbl.add_theme_font_override("font", _font)
	_dave_status_lbl.add_theme_font_size_override("font_size", 13)
	_dave_status_lbl.add_theme_color_override("font_color", Color(1.0, 0.94, 0.72, 0.95))
	_dave_status_lbl.add_theme_color_override("font_outline_color", Color(0.03, 0.04, 0.08, 0.95))
	_dave_status_lbl.add_theme_constant_override("outline_size", 3)
	_dave_stage.add_child(_dave_status_lbl)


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


func setup(runtime_node: Node, audio_mgr: Node, logical_w: int = 1024, logical_h: int = 576) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_logical_size = Vector2(float(maxi(logical_w, 320)), float(maxi(logical_h, 180)))
	_apply_choice_layout_for_viewport()
	_load_vfs_choice_textures()


func _apply_choice_layout_for_viewport() -> void:
	var is_720p := _logical_size.x > 1024.0
	var btn_sz := Vector2(720.0, 68.0) if is_720p else Vector2(560.0, 56.0)
	var fsz := 24 if is_720p else 21
	if _choice_vbox != null:
		_choice_vbox.add_theme_constant_override("separation", 18 if is_720p else 14)
	for btn in _choice_buttons:
		btn.custom_minimum_size = btn_sz
		btn.add_theme_font_size_override("font_size", fsz)


func _load_vfs_choice_textures() -> void:
	if _runtime == null or not _runtime.has_method("load_ui_hg3_entry"):
		return
	_choice_tex_normal = null
	_choice_tex_hover = null
	var n_res: Dictionary = _runtime.call("load_ui_hg3_entry", "sel2", 100)
	if not bool(n_res.get("ok", false)):
		n_res = _runtime.call("load_ui_hg3_entry", "sys_sel", 0)
	if not bool(n_res.get("ok", false)):
		n_res = _runtime.call("load_ui_hg3_entry", "sys_select", 0)
	var h_res: Dictionary = _runtime.call("load_ui_hg3_entry", "sel2", 300)
	if not bool(h_res.get("ok", false)):
		h_res = _runtime.call("load_ui_hg3_entry", "sys_sel", 2)
	if not bool(h_res.get("ok", false)):
		h_res = _runtime.call("load_ui_hg3_entry", "sys_select", 1)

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


func show_choices(choice_seq: int, options: Array, choice_fes: String = "") -> void:
	_active_choice_seq = choice_seq
	_choice_submitting = false
	if choice_fes.strip_edges().to_lower() == "dave_select":
		_choice_blocker.visible = false
		for btn in _choice_buttons:
			btn.visible = false
		_show_dave_select_modal()
		return

	_hide_dave_select_modal()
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
	_hide_dave_select_modal()


func is_choice_visible() -> bool:
	return (_choice_blocker != null and _choice_blocker.visible) or is_dave_select_visible()


func is_dave_select_visible() -> bool:
	return _dave_active and _dave_blocker != null and _dave_blocker.visible


func _show_dave_select_modal() -> void:
	_release_dave_textures()
	var vp_sz := get_viewport().get_visible_rect().size if get_viewport() != null else Vector2(1024.0, 576.0)
	if vp_sz.x > 0.0 and vp_sz.y > 0.0 and _dave_stage != null:
		_dave_stage.scale = Vector2(vp_sz.x / 1024.0, vp_sz.y / 576.0)

	var has_ui_loader := _runtime != null and _runtime.has_method("load_ui_hg3_entry")
	if has_ui_loader:
		# 1. 加载 6 层背景（0, 1, 2, 4, 5, 6）
		for i in range(DAVE_BG_ENTRIES.size()):
			var res: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", DAVE_BG_ENTRIES[i])
			var bg := _dave_bg_layers[i]
			if bool(res.get("ok", false)) and res.get("texture", null) != null:
				var tex: Texture2D = res.get("texture", null)
				bg.texture = tex
				bg.position = Vector2(float(res.get("offset_x", 0)), float(res.get("offset_y", 0)))
				bg.size = Vector2(float(res.get("width", tex.get_width())), float(res.get("height", tex.get_height())))
				bg.visible = true
			else:
				bg.texture = null
				bg.visible = false

		# 1.5 加载 6 条 EVB 汉化紫框频道标题（entry 300..305），默认展示第 0 项
		for i in range(DAVE_OPTION_COUNT):
			var rt: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", DAVE_TITLE_ENTRY_BASE + i)
			if bool(rt.get("ok", false)) and rt.get("texture", null) != null:
				var ttex: Texture2D = rt.get("texture", null)
				_dave_title_metas[i] = {
					"tex": ttex,
					"pos": Vector2(float(rt.get("offset_x", 30)), float(rt.get("offset_y", 131))),
					"size": Vector2(float(rt.get("width", ttex.get_width())), float(rt.get("height", ttex.get_height()))),
				}
			else:
				_dave_title_metas[i] = {"tex": null, "pos": Vector2.ZERO, "size": Vector2.ZERO}
		_apply_dave_title_index(0)

		# 2. 加载 6 个选项贴图（200..205 normal / 210..215 hover）与通关勾标（220..225）
		for i in range(DAVE_OPTION_COUNT):
			var slot: Dictionary = _dave_opt_slots[i]
			slot["hovered"] = false
			var rn: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", 200 + i)
			var rh: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", 210 + i)
			var rc: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", 220 + i)
			var tn: Texture2D = rn.get("texture", null) if bool(rn.get("ok", false)) else null
			var th: Texture2D = rh.get("texture", null) if bool(rh.get("ok", false)) else null
			var tc: Texture2D = rc.get("texture", null) if bool(rc.get("ok", false)) else null
			slot["tex_n"] = tn
			slot["tex_h"] = th if th != null else tn
			slot["has_tex"] = (tn != null)
			if tn != null:
				var btn: TextureButton = slot["btn"]
				btn.position = Vector2(float(rn.get("offset_x", btn.position.x)), float(rn.get("offset_y", btn.position.y)))
				btn.size = Vector2(maxf(float(rn.get("width", tn.get_width())), 48.0), maxf(float(rn.get("height", tn.get_height())), 36.0))
				(slot["fallback_panel"] as Control).visible = false
				(slot["fallback_label"] as Control).visible = false
			else:
				(slot["fallback_panel"] as Control).visible = true
				(slot["fallback_label"] as Control).visible = true

			var cicon: TextureRect = slot["clear_icon"]
			if tc != null:
				cicon.texture = tc
				cicon.position = Vector2(float(rc.get("offset_x", 0)), float(rc.get("offset_y", 0)))
				cicon.size = Vector2(float(rc.get("width", tc.get_width())), float(rc.get("height", tc.get_height())))
				slot["has_clear_tex"] = true
			else:
				cicon.texture = null
				slot["has_clear_tex"] = false

		# 3. 加载 2 个 $1001 切换按钮（100/110 ON=18x11@(175,531)，101/111 OFF=24x11@(208,531)）
		#    VisualTex 严格保持原始像素尺寸与原盘绝对坐标，不拉伸；按钮点击热区适度外扩且在 '/' 两侧严格分离
		for sidx in range(_dave_switch_slots.size()):
			var sw: Dictionary = _dave_switch_slots[sidx]
			var roff: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", int(sw["entry_off"]))
			var ron: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", int(sw["entry_on"]))
			var toff: Texture2D = roff.get("texture", null) if bool(roff.get("ok", false)) else null
			var ton: Texture2D = ron.get("texture", null) if bool(ron.get("ok", false)) else null
			sw["tex_off"] = toff
			sw["tex_on"] = ton if ton != null else toff
			sw["has_tex"] = (toff != null)
			if toff != null:
				var sbtn: TextureButton = sw["btn"]
				var svis: TextureRect = sw["visual"]
				var orig_x := float(roff.get("offset_x", sbtn.position.x))
				var orig_y := float(roff.get("offset_y", sbtn.position.y))
				var orig_w := float(roff.get("width", toff.get_width()))
				var orig_h := float(roff.get("height", toff.get_height()))
				var pad_l := 6.0 if sidx == 0 else 4.0
				var pad_r := 4.0 if sidx == 0 else 6.0
				var pad_y := 9.0
				sbtn.position = Vector2(orig_x - pad_l, orig_y - pad_y)
				sbtn.size = Vector2(orig_w + pad_l + pad_r, orig_h + pad_y * 2.0)
				svis.position = Vector2(pad_l, pad_y)
				svis.size = Vector2(orig_w, orig_h)
				(sw["fallback_panel"] as Control).visible = false
				(sw["fallback_label"] as Control).visible = false
			else:
				(sw["fallback_panel"] as Control).visible = true
				(sw["fallback_label"] as Control).visible = true

		# 4. 加载 EVB 已汉化顶部字幕条（entry 400..409，顺序轮换确保每次展示清晰中文字幕）
		if _dave_telop_rect != null:
			var rtel: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", DAVE_TELOP_ENTRY_BASE + (_dave_telop_idx % DAVE_TELOP_COUNT))
			_dave_telop_idx = (_dave_telop_idx + 1) % DAVE_TELOP_COUNT
			if bool(rtel.get("ok", false)) and rtel.get("texture", null) != null:
				var tel_tex: Texture2D = rtel.get("texture", null)
				_dave_telop_rect.texture = tel_tex
				_dave_telop_rect.position = Vector2(float(rtel.get("offset_x", 3)), float(rtel.get("offset_y", 13)))
				_dave_telop_rect.size = Vector2(float(rtel.get("width", tel_tex.get_width())), float(rtel.get("height", tel_tex.get_height())))
				_dave_telop_rect.visible = true
			else:
				_dave_telop_rect.texture = null
				_dave_telop_rect.visible = false

		# 5. 加载戴夫立绘（entry 501，位于所有按钮之上，MOUSE_FILTER_IGNORE）
		if _dave_char_rect != null:
			var rch: Dictionary = _runtime.call("load_ui_hg3_entry", "dave_select", DAVE_CHAR_ENTRY)
			if bool(rch.get("ok", false)) and rch.get("texture", null) != null:
				var ctex: Texture2D = rch.get("texture", null)
				_dave_char_rect.texture = ctex
				_dave_char_rect.position = Vector2(float(rch.get("offset_x", 716)), float(rch.get("offset_y", 66)))
				_dave_char_rect.size = Vector2(float(rch.get("width", ctex.get_width())), float(rch.get("height", ctex.get_height())))
				_dave_char_rect.visible = true
			else:
				_dave_char_rect.texture = null
				_dave_char_rect.visible = false

	_refresh_dave_vars_and_visuals()
	_dave_active = true
	_dave_blocker.visible = true


func _hide_dave_select_modal() -> void:
	_dave_active = false
	if _dave_blocker != null:
		_dave_blocker.visible = false
	_release_dave_textures()


func _release_dave_textures() -> void:
	for bg in _dave_bg_layers:
		bg.texture = null
		bg.visible = false
	if _dave_title_rect != null:
		_dave_title_rect.texture = null
		_dave_title_rect.visible = false
	for i in range(_dave_title_metas.size()):
		_dave_title_metas[i]["tex"] = null
	if _dave_telop_rect != null:
		_dave_telop_rect.texture = null
		_dave_telop_rect.visible = false
	if _dave_char_rect != null:
		_dave_char_rect.texture = null
		_dave_char_rect.visible = false
	for slot in _dave_opt_slots:
		(slot["visual"] as TextureRect).texture = null
		(slot["clear_icon"] as TextureRect).texture = null
		(slot["clear_icon"] as TextureRect).visible = false
		slot["tex_n"] = null
		slot["tex_h"] = null
		slot["has_tex"] = false
		slot["has_clear_tex"] = false
	for sw in _dave_switch_slots:
		(sw["visual"] as TextureRect).texture = null
		sw["tex_off"] = null
		sw["tex_on"] = null
		sw["has_tex"] = false


func _refresh_dave_vars_and_visuals() -> void:
	if _runtime != null and _runtime.has_method("get_global_var"):
		_dave_var_716 = int(_runtime.call("get_global_var", 716))
		_dave_var_1001 = 1 if int(_runtime.call("get_global_var", 1001)) != 0 else 0
	else:
		_dave_var_716 = 0
		_dave_var_1001 = 0

	var cleared_cnt := 0
	for i in range(_dave_opt_slots.size()):
		var slot: Dictionary = _dave_opt_slots[i]
		var cleared := (_dave_var_716 & (1 << i)) != 0
		slot["cleared"] = cleared
		if cleared:
			cleared_cnt += 1
		var cicon: TextureRect = slot["clear_icon"]
		var cfb: Label = slot["clear_fallback"]
		if bool(slot["has_clear_tex"]):
			cicon.visible = cleared
			cfb.visible = false
		else:
			cicon.visible = false
			cfb.visible = cleared
		_refresh_dave_opt_visual(i)

	# 实盘 dave_select.fes：$1001==0 -> btn_switch[0] 亮(110) / btn_switch[1] 暗(101)；$1001==1 相反
	for sw in _dave_switch_slots:
		var is_active := (int(sw["val"]) == _dave_var_1001)
		var vis: TextureRect = sw["visual"]
		if bool(sw["has_tex"]):
			vis.texture = sw["tex_on"] if is_active else sw["tex_off"]
			vis.visible = true
		else:
			vis.texture = null
			vis.visible = false
			var fp: Panel = sw["fallback_panel"]
			fp.modulate = Color(1.18, 1.12, 0.82, 1.0) if is_active else Color(0.75, 0.78, 0.85, 0.90)

	if _dave_status_lbl != null:
		var mode_name := "dav01 ($1001=1)" if _dave_var_1001 == 1 else "dav02 ($1001=0)"
		_dave_status_lbl.text = "戴夫频道通关：%d / 6  |  当前语音模式：%s" % [cleared_cnt, mode_name]


func _apply_dave_title_index(idx: int) -> void:
	if _dave_title_rect == null or idx < 0 or idx >= _dave_title_metas.size():
		return
	_dave_active_title_idx = idx
	var m: Dictionary = _dave_title_metas[idx]
	var tex: Texture2D = m.get("tex", null)
	if tex != null:
		_dave_title_rect.texture = tex
		_dave_title_rect.position = m.get("pos", Vector2(30.0, 131.0))
		_dave_title_rect.size = m.get("size", Vector2(float(tex.get_width()), float(tex.get_height())))
		_dave_title_rect.visible = true
	else:
		_dave_title_rect.texture = null
		_dave_title_rect.visible = false


func _on_dave_opt_hover(idx: int, hovered: bool) -> void:
	if idx < 0 or idx >= _dave_opt_slots.size():
		return
	_dave_opt_slots[idx]["hovered"] = hovered
	_refresh_dave_opt_visual(idx)
	if hovered:
		_apply_dave_title_index(idx)


func _refresh_dave_opt_visual(idx: int) -> void:
	var slot: Dictionary = _dave_opt_slots[idx]
	var vis: TextureRect = slot["visual"]
	if bool(slot["has_tex"]):
		vis.texture = slot["tex_h"] if bool(slot["hovered"]) else slot["tex_n"]
		vis.visible = true
	else:
		vis.texture = null
		vis.visible = false


func _on_dave_opt_gui_input(event: InputEvent, idx: int) -> void:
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
		if not _choice_submitting and _active_choice_seq >= 0:
			_choice_submitting = true
			var seq := _active_choice_seq
			hide_choices()
			choice_selected.emit(seq, idx)


func _on_dave_switch_gui_input(event: InputEvent, target_val: int) -> void:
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
		if _runtime != null and _runtime.has_method("set_global_var"):
			_runtime.call("set_global_var", 1001, 1 if target_val != 0 else 0)
		_refresh_dave_vars_and_visuals()


func get_dave_option_global_rect(idx: int) -> Rect2:
	if not is_dave_select_visible() or idx < 0 or idx >= _dave_opt_slots.size():
		return Rect2()
	return (_dave_opt_slots[idx]["btn"] as Control).get_global_rect()


func get_dave_switch_global_rect(sidx: int) -> Rect2:
	if not is_dave_select_visible() or sidx < 0 or sidx >= _dave_switch_slots.size():
		return Rect2()
	return (_dave_switch_slots[sidx]["btn"] as Control).get_global_rect()


func get_dave_debug_state() -> Dictionary:
	var tex_cnt := 0
	var cleared_mask := 0
	for i in range(_dave_opt_slots.size()):
		if bool(_dave_opt_slots[i]["has_tex"]):
			tex_cnt += 1
		if bool(_dave_opt_slots[i]["cleared"]):
			cleared_mask |= (1 << i)
	var title_loaded := 0
	for m in _dave_title_metas:
		if m.get("tex", null) != null:
			title_loaded += 1
	var char_z_ok := false
	if _dave_char_rect != null and _dave_opt_slots.size() >= DAVE_OPTION_COUNT:
		var last_opt_btn: Control = _dave_opt_slots[DAVE_OPTION_COUNT - 1]["btn"]
		char_z_ok = _dave_char_rect.get_index() > last_opt_btn.get_index() and _dave_char_rect.mouse_filter == Control.MOUSE_FILTER_IGNORE
	var sw0_sz: Vector2 = (_dave_switch_slots[0]["visual"] as Control).size if _dave_switch_slots.size() > 0 else Vector2.ZERO
	var sw1_sz: Vector2 = (_dave_switch_slots[1]["visual"] as Control).size if _dave_switch_slots.size() > 1 else Vector2.ZERO
	return {
		"visible": is_dave_select_visible(),
		"textured_options": tex_cnt,
		"var_716": _dave_var_716,
		"cleared_mask": cleared_mask,
		"var_1001": _dave_var_1001,
		"title_loaded_count": title_loaded,
		"active_title_idx": _dave_active_title_idx,
		"title_visible": _dave_title_rect != null and _dave_title_rect.visible,
		"telop_visible": _dave_telop_rect != null and _dave_telop_rect.visible,
		"char_501_visible": _dave_char_rect != null and _dave_char_rect.visible,
		"char_501_z_after_opts": char_z_ok,
		"sw0_visual_size": sw0_sz,
		"sw1_visual_size": sw1_sz,
	}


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
	if notify_vm:
		movie_completed.emit(mname, true, freed)
	# 仅在回调未串联起播下一段影片（如 BLA_M001 三段连播）时恢复 BGM，杜绝段间闪响
	if not _movie_active and _audio_mgr != null and _audio_mgr.has_method("resume_after_movie"):
		_audio_mgr.call("resume_after_movie")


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
	_release_dave_textures()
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


## 按第三部 720p `eyecatch.fes` L997-L1016 原厂公式拆解年份数字（支持 $154<0 取绝对值与 $154>=1000 扩展码）。
func _split_ec_year_g3(raw_val: int) -> Array[int]:
	var y: int = abs(raw_val)
	if y >= 1000:
		var y0 := y % 100
		if y0 > 10:
			y0 = 10
		var y1 := (y / 100) - 10
		if (y / 100) >= 20 or y1 < 0:
			y1 = 10
		return [clampi(y0, 0, 10), clampi(y1, 0, 10)]
	if y >= 110:
		return [10, 10]
	if y >= 100:
		return [10, 1]
	return [y % 10, clampi(y / 10, 0, 10)]


func _bind_ec_entry(rect: TextureRect, slot_tag: String, entry_id: int) -> bool:
	if _runtime == null or not _runtime.has_method("load_eyecatch_entry"):
		return false
	var res: Dictionary = _runtime.call("load_eyecatch_entry", slot_tag, _ec_asset_name, entry_id)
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


func _apply_ec_stage_canvas(canvas_w: float, canvas_h: float) -> void:
	_ec_canvas_size = Vector2(canvas_w, canvas_h)
	_ec_stage.size = _ec_canvas_size
	_ec_pl0.size = _ec_canvas_size
	_ec_bg_rect.size = _ec_canvas_size
	_ec_ebg0_rect.size = _ec_canvas_size
	_ec_pl1.size = _ec_canvas_size
	_ec_pl2.size = _ec_canvas_size
	_ec_pl3.size = _ec_canvas_size
	_ec_card_rect.size = _ec_canvas_size
	var vp_sz := get_viewport().get_visible_rect().size if get_viewport() != null else _logical_size
	if vp_sz.x > 0.0 and vp_sz.y > 0.0:
		_ec_stage.scale = Vector2(vp_sz.x / canvas_w, vp_sz.y / canvas_h)
	else:
		_ec_stage.scale = Vector2.ONE


## 启动原版 Eyecatch 过场演出（严格按 `style` 枚举分发：Grisaia3 走 720p `sys_eyecatch.hg3` 无 1.25× 二次缩放与 se906；Grisaia12 走 576p `eyecatch.hg3`）。
func play_eyecatch(ec_dict: Dictionary) -> void:
	if _ec_active:
		stop_eyecatch_immediately(false)
	if _runtime == null:
		call_deferred("_emit_eyecatch_completed", str(ec_dict.get("kind", "")), false)
		return

	_ec_style = str(ec_dict.get("style", "grisaia12")).strip_edges().to_lower()
	_ec_last_style = _ec_style
	_ec_kind = str(ec_dict.get("kind", "eyecatch02")).strip_edges().to_lower()
	_ec_elapsed = 0.0
	_ec_hamon_frame = -1
	_ec_datedisp_started = false
	_ec_placedisp_started = false
	_ec_fadeout_started = false
	_ec_fadeout_start_t = 0.0
	_ec_played_count += 1

	_clear_ec_visuals_only()

	if _ec_style == "grisaia3":
		# 第三部 720p `sys_eyecatch.hg3` 原生多图层水波/日期动画（严禁 1.25× 二次缩放，严禁播放 se906）
		_ec_asset_name = "sys_eyecatch"
		_ec_hamon_max_frame = 24 # 原盘 eyecatch.fes L1046: \200 < 25 -> 1100..1124 共 25 帧
		_apply_ec_stage_canvas(1280.0, 720.0)
		_ec_pl3.pivot_offset = Vector2(512.0, 0.0) # 原盘 eyecatch.fes L941: pl[3] BASE=(512,0)

		var bg_name := str(ec_dict.get("bg_name", "")).strip_edges()
		if not bg_name.is_empty() and _runtime.has_method("load_eyecatch_bg"):
			var bg_res: Dictionary = _runtime.call("load_eyecatch_bg", bg_name)
			if bool(bg_res.get("ok", false)):
				var btex: Texture2D = bg_res.get("texture", null)
				if btex != null:
					_ec_bg_rect.texture = btex
					_ec_bg_rect.position = Vector2.ZERO
					_ec_bg_rect.size = _ec_canvas_size
					_ec_bg_rect.visible = true

		# img_bgi[0] = entry 0；img_bgi[1] 按原盘 ID.0=1 / ID.1=2 对应 bg_overlay_id (0 -> 1, 1 -> 2)
		_bind_ec_entry(_ec_ebg0_rect, "ebg0", 0)
		var bg_ov := int(ec_dict.get("bg_overlay_id", 1))
		_ec_bgi1_entry = 1 if bg_ov == 0 else 2
		_bind_ec_entry(_ec_ebg1_rect, "ebg1", _ec_bgi1_entry)

		var d_min := _split_ec_digits(int(ec_dict.get("minute", 0)), false)
		var d_hr := _split_ec_digits(int(ec_dict.get("hour", 0)), false)
		var d_day := _split_ec_digits(int(ec_dict.get("day", 0)), false)
		var d_mon := _split_ec_digits(int(ec_dict.get("month", 0)), false)
		var y_disp := int(ec_dict.get("year_display", abs(int(ec_dict.get("year", 0)))))
		var d_yr := _split_ec_year_g3(y_disp)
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

		# 地点文字（1000..1067 共 68 处）与波纹底板 1106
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
		# 第一/二部 576p `eyecatch.hg3`（保持既有逻辑 100% 零退化）
		_ec_asset_name = "eyecatch"
		_ec_hamon_max_frame = 25
		_ec_bgi1_entry = 1
		_apply_ec_stage_canvas(1024.0, 576.0)
		_ec_pl3.pivot_offset = Vector2(512.0, 0.0)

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
						_ec_bg_rect.size = _ec_canvas_size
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
						_ec_bg_rect.size = _ec_canvas_size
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
	if _ec_style == "grisaia3" or _ec_kind == "eyecatch02":
		_step_eyecatch02()
	else:
		_step_eyecatch_card()


func _step_eyecatch02() -> void:
	# 1. pl[0] 淡入 25 帧 (0.417s)
	if not _ec_fadeout_started:
		_ec_pl0.modulate.a = clampf(_ec_elapsed / 0.417, 0.0, 1.0)

	# 2. 白色圆弧波纹 hamon（每 2 帧 = 0.0333s 步进一帧；G1/G2 0..25 共 26 帧，G3 0..24 共 25 帧）
	if _ec_elapsed >= 0.017 and not _ec_fadeout_started:
		var target_frame := int(floor((_ec_elapsed - 0.017) / 0.033333))
		if target_frame <= _ec_hamon_max_frame:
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
			# 波纹完毕后保留短暂定格，随后 60 帧 (1.0s) 整体淡出（#END）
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


func get_last_eyecatch_style() -> String:
	return _ec_last_style


func get_eyecatch_debug_state() -> Dictionary:
	return {
		"active": _ec_active,
		"style": _ec_style,
		"last_style": _ec_last_style,
		"kind": _ec_kind,
		"asset_name": _ec_asset_name,
		"canvas_size": _ec_canvas_size,
		"stage_scale": _ec_stage.scale if _ec_stage != null else Vector2.ONE,
		"bgi1_entry": _ec_bgi1_entry,
		"hamon_max_frame": _ec_hamon_max_frame,
		"elapsed": _ec_elapsed,
		"hamon_frame": _ec_hamon_frame,
		"datedisp_started": _ec_datedisp_started,
		"placedisp_started": _ec_placedisp_started,
		"played_count": _ec_played_count,
		"ec_textures_alive": int(_runtime.call("get_eyecatch_texture_count")) if _runtime != null and _runtime.has_method("get_eyecatch_texture_count") else 0,
	}
