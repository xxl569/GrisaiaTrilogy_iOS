extends Control
class_name MetaExtraPanel
## Extra 多作品鉴赏面板（G1 4 页签 / G2 5 页签：CG / 剧情回想 / H 回想 / BGM / 影片；运行期严格 0 add_child）：
## 1. CG 鉴赏（G1 165组 / G2 131组）：固定 4×3 = 12 格缩略图池，Rust CPU 侧缩至 208×117 后传入；全屏浏览单图复用；
## 2. 剧情回想（G1 16段 / G2 86段）：动态分组 + 分页（固定 2×5 = 10 槽），优先渲染原盘/EVB 汉化贴图按钮；
## 3. H 回想（G2 独立第 5 页签 19 段，G1 自动隐藏）：动态分组 + 分页（固定 4×2 = 8 格缩略图池），优先渲染 cg_thum_*；
## 4. BGM 鉴赏（G1 41曲 / G2 63曲）：固定 2×6 = 12 槽分页，优先渲染 bgmsel2/bgmsel 原盘贴图按钮；
## 5. 影片鉴赏（G1 13条 / G2 8条）：固定 14 槽网格，优先渲染 moviemode 原盘贴图按钮，复用 ChoiceAndMovieLayer；
## 6. 严禁暴露 PC 桌面特典 export/*.zt；离页/关窗即刻置空全部贴图引用并触发 purge_unused_textures()。

signal close_requested
signal play_extra_movie_requested(movie_name: String)
signal start_recollection_requested(script_name: String, kaisou_id: int)

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const CG_PER_PAGE := 12
const CG_TAB_POOL_SIZE := 4
const BGM_PER_PAGE := 12
const MOVIE_POOL_SIZE := 14
const REC_HERO_POOL_SIZE := 10
const REC_PER_PAGE := 10
const HREC_HERO_POOL_SIZE := 8
const HREC_PER_PAGE := 8
const SYSVOICE_CHAR_POOL_SIZE := 10
const SYSVOICE_EVENT_POOL_SIZE := 29

const SYSVOICE_EVENT_LABELS := {
	"logo": "01. 品牌 Logo",
	"title": "02. 标题画面",
	"new_game": "03. 开始游戏",
	"continue": "04. 继续游戏",
	"extra": "05. 鉴赏模式",
	"info": "06. 信息页面",
	"config": "07. 环境设置",
	"to_title": "08. 返回标题",
	"exit_confirm": "09. 退出确认",
	"save_open": "10. 打开存档",
	"load_open": "11. 打开读档",
	"sound_tab": "12. 音频设置",
	"text_tab": "13. 文字设置",
	"dialog_tab": "14. 确认设置",
	"cg": "15. CG 鉴赏",
	"scene": "16. 场景回想",
	"bgm": "17. BGM 鉴赏",
	"secret": "18. 系统语音",
	"jump_confirm": "19. 跳转确认",
	"return_confirm": "20. 回退确认",
	"select_char": "21. 选定角色",
	"voltest": "22. 音量测试",
	"voiceon": "23. 语音开启",
	"delete_confirm": "24. 删除存档",
	"all_delete_confirm": "25. 清空存档",
	"hscene": "26. H 场景回想",
	"movie": "27. 影片鉴赏",
	"shortcut_tab": "28. 快捷操作",
	"progress_tab": "29. 攻略进度",
}

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null
var _is_720p_layout: bool = false

var _catalog: Dictionary = {}
var _has_hscene_tab: bool = false
var _has_cg_tabs: bool = false
var _has_sysvoice_gallery: bool = false
var _cg_tabs_meta: Array = []
var _cg_tab_idx: int = 0
var _sysvoice_gallery: Array = []
var _sysvoice_char_idx: int = 0
var _sysvoice_played_count: int = 0
var _active_tab: String = "cg" # "cg" | "recollection" | "hscene" | "bgm" | "movie" | "sysvoice"
var _cg_page: int = 0
var _bgm_page: int = 0
var _rec_hero_groups: Array[String] = []
var _rec_hero_idx: int = 0
var _rec_page: int = 0
var _hrec_hero_groups: Array[String] = []
var _hrec_hero_idx: int = 0
var _hrec_page: int = 0

var _top_bar: ColorRect = null
var _top_title_lbl: Label = null
var _tabs_box: HBoxContainer = null
var _top_back_btn: Button = null
var _body_root: Control = null
var _bot_bar: ColorRect = null
var _tab_buttons: Dictionary = {}
var _pages: Dictionary = {}
var _status_label: Label = null

# CG 4 分组页签池 + 12 格缩略图池与全屏浏览单图
var _cg_tab_hbox: HBoxContainer = null
var _cg_tab_btns: Array[Button] = []
var _cg_prev_btn: Button = null
var _cg_next_btn: Button = null
var _cg_cards: Array[Dictionary] = []
var _cg_page_label: Label = null
var _cg_full_overlay: ColorRect = null
var _cg_full_tex: TextureRect = null
var _cg_full_caption: Label = null
var _cg_full_close_btn: Button = null
var _cg_full_active: bool = false
var _cg_full_variants: PackedStringArray = PackedStringArray()
var _cg_full_variant_idx: int = 0
var _cg_full_group_base: String = ""
var _cg_viewed_count: int = 0

# BGM 固定 12 槽池（支持原盘/EVB 贴图按钮三态 + 文本回退）
var _bgm_prev_btn: Button = null
var _bgm_stop_btn: Button = null
var _bgm_next_btn: Button = null
var _bgm_rows: Array[Dictionary] = []
var _bgm_page_label: Label = null
var _bgm_now_label: Label = null

# 影片固定 14 槽池（支持 moviemode/sys_movie_thum 贴图按钮 + 文本回退）
var _movie_header_label: Label = null
var _movie_cards: Array[Dictionary] = []

# 剧情回想动态分组 + 10 槽分页池
var _rec_hero_hbox: HBoxContainer = null
var _rec_hero_btns: Array[Button] = []
var _rec_prev_btn: Button = null
var _rec_next_btn: Button = null
var _rec_page_label: Label = null
var _rec_cards: Array[Dictionary] = []

# H 回想动态分组 + 8 格缩略图分页池（第二/三部专属）
var _hrec_hero_hbox: HBoxContainer = null
var _hrec_hero_btns: Array[Button] = []
var _hrec_prev_btn: Button = null
var _hrec_next_btn: Button = null
var _hrec_page_label: Label = null
var _hrec_cards: Array[Dictionary] = []

# 第三部系统语音鉴赏静态池（10 角色 × 29 事件，严格无 PC 导出 WAV）
var _sv_now_label: Label = null
var _sv_stop_btn: Button = null
var _sv_char_slots: Array[Dictionary] = [] # [{btn, visual, tex_n, tex_h, hovered, has_tex}]
var _sv_event_btns: Array[Dictionary] = [] # [{btn, event_id, asset_name}]

var _runtime_add_child_count: int = 0


func _ready() -> void:
	name = "ExtraPanel"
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
			close_requested.emit()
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


func _make_btn(bname: String, txt: String, font_sz: int = 14) -> Button:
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
	btn.add_theme_color_override("font_disabled_color", Color(0.45, 0.48, 0.56, 0.70))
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


func _make_label(txt: String, font_sz: int = 14, col: Color = Color(0.94, 0.96, 1.0, 1.0)) -> Label:
	var lbl := Label.new()
	lbl.text = txt
	lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		lbl.add_theme_font_override("font", _font)
	lbl.add_theme_font_size_override("font_size", font_sz)
	lbl.add_theme_color_override("font_color", col)
	return lbl


func _attach_btn_visual(btn: Button) -> TextureRect:
	var tr := TextureRect.new()
	tr.name = "BtnVisualTex"
	tr.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	tr.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	tr.mouse_filter = Control.MOUSE_FILTER_IGNORE
	tr.visible = false
	btn.add_child(tr)
	tr.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	tr.offset_left = 4.0
	tr.offset_top = 3.0
	tr.offset_right = -4.0
	tr.offset_bottom = -3.0
	return tr


func _build_ui() -> void:
	var bg := ColorRect.new()
	bg.color = Color(0.04, 0.05, 0.09, 0.95)
	bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(bg)
	bg.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	# 顶栏：最多 6 大鉴赏页签（CG / 剧情回想 / H 回想 / BGM / 影片 / 系统语音）+ 返回标题
	_top_bar = ColorRect.new()
	var top := _top_bar
	top.position = Vector2(0.0, 0.0)
	top.size = Vector2(1024.0, 48.0)
	top.color = Color(0.08, 0.11, 0.18, 0.98)
	top.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(top)

	_top_title_lbl = _make_label("EXTRA / 鉴赏模式", 20, Color(1.0, 0.94, 0.76, 1.0))
	var title := _top_title_lbl
	title.position = Vector2(18.0, 10.0)
	title.size = Vector2(204.0, 28.0)
	top.add_child(title)

	_tabs_box = HBoxContainer.new()
	var tabs_box := _tabs_box
	tabs_box.position = Vector2(226.0, 8.0)
	tabs_box.size = Vector2(648.0, 32.0)
	tabs_box.add_theme_constant_override("separation", 6)
	tabs_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	top.add_child(tabs_box)

	var tab_defs := [
		{"id": "cg", "label": "CG 鉴赏"},
		{"id": "recollection", "label": "剧情回想"},
		{"id": "hscene", "label": "H 回想"},
		{"id": "bgm", "label": "BGM 鉴赏"},
		{"id": "movie", "label": "影片鉴赏"},
		{"id": "sysvoice", "label": "系统语音"},
	]
	for td in tab_defs:
		var tid: String = str(td["id"])
		var tb := _make_btn("ExtraTab_%s" % tid, str(td["label"]), 14)
		tb.custom_minimum_size = Vector2(122.0, 32.0)
		if tid == "hscene" or tid == "sysvoice":
			tb.visible = false
		tb.gui_input.connect(_on_tab_gui_input.bind(tid))
		tabs_box.add_child(tb)
		_tab_buttons[tid] = tb

	_top_back_btn = _make_btn("ExtraCloseBtn", "返回标题", 15)
	var back_btn := _top_back_btn
	back_btn.position = Vector2(884.0, 8.0)
	back_btn.size = Vector2(122.0, 32.0)
	back_btn.gui_input.connect(_on_close_gui_input)
	top.add_child(back_btn)

	# 中部内容区
	_body_root = Control.new()
	var body := _body_root
	body.position = Vector2(0.0, 48.0)
	body.size = Vector2(1024.0, 488.0)
	body.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(body)

	_build_cg_page(body)
	_build_recollection_page(body)
	_build_hscene_page(body)
	_build_bgm_page(body)
	_build_movie_page(body)
	_build_sysvoice_page(body)

	# 底状态栏
	_bot_bar = ColorRect.new()
	var bot := _bot_bar
	bot.position = Vector2(0.0, 536.0)
	bot.size = Vector2(1024.0, 40.0)
	bot.color = Color(0.07, 0.09, 0.15, 0.96)
	bot.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(bot)

	_status_label = _make_label("", 13, Color(0.76, 0.85, 0.98, 0.95))
	_status_label.position = Vector2(20.0, 10.0)
	_status_label.size = Vector2(984.0, 22.0)
	bot.add_child(_status_label)

	# 全屏 CG 浏览覆盖层（单张全屏 TextureRect，切图/退出立即置 null 释放大纹理）
	_cg_full_overlay = ColorRect.new()
	_cg_full_overlay.name = "CgFullscreenOverlay"
	_cg_full_overlay.color = Color(0.0, 0.0, 0.0, 1.0)
	_cg_full_overlay.mouse_filter = Control.MOUSE_FILTER_STOP
	_cg_full_overlay.visible = false
	_cg_full_overlay.gui_input.connect(_on_cg_full_gui_input)
	add_child(_cg_full_overlay)
	_cg_full_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_cg_full_tex = TextureRect.new()
	_cg_full_tex.name = "CgFullTextureRect"
	_cg_full_tex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_cg_full_tex.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_cg_full_tex.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_cg_full_overlay.add_child(_cg_full_tex)
	_cg_full_tex.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_cg_full_caption = _make_label("", 14, Color(1.0, 0.97, 0.86, 0.92))
	_cg_full_caption.position = Vector2(18.0, 540.0)
	_cg_full_caption.size = Vector2(820.0, 26.0)
	_cg_full_caption.add_theme_color_override("font_outline_color", Color(0.0, 0.0, 0.0, 0.95))
	_cg_full_caption.add_theme_constant_override("outline_size", 3)
	_cg_full_overlay.add_child(_cg_full_caption)

	_cg_full_close_btn = _make_btn("CgFullCloseBtn", "返回列表", 14)
	_cg_full_close_btn.position = Vector2(896.0, 534.0)
	_cg_full_close_btn.size = Vector2(112.0, 32.0)
	_cg_full_close_btn.gui_input.connect(_on_cg_full_close_gui_input)
	_cg_full_overlay.add_child(_cg_full_close_btn)


func _build_cg_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_cg"
	page.size = parent.size
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["cg"] = page

	# 第三部 4 页签 CG 分组栏（预建 4 按钮池，G1/G2 自动隐藏，0 add_child）
	_cg_tab_hbox = HBoxContainer.new()
	_cg_tab_hbox.name = "CgGroupTabBox"
	_cg_tab_hbox.position = Vector2(28.0, 10.0)
	_cg_tab_hbox.size = Vector2(1224.0, 36.0)
	_cg_tab_hbox.add_theme_constant_override("separation", 10)
	_cg_tab_hbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_cg_tab_hbox.visible = false
	page.add_child(_cg_tab_hbox)
	for ti in range(CG_TAB_POOL_SIZE):
		var ctb := _make_btn("CgGroupTabBtn_%d" % ti, "", 15)
		ctb.custom_minimum_size = Vector2(220.0, 34.0)
		ctb.visible = false
		ctb.gui_input.connect(_on_cg_group_tab_gui_input.bind(ti))
		_cg_tab_hbox.add_child(ctb)
		_cg_tab_btns.append(ctb)

	_cg_prev_btn = _make_btn("CgPrevPageBtn", "◀ 上一页", 14)
	_cg_prev_btn.position = Vector2(24.0, 10.0)
	_cg_prev_btn.size = Vector2(116.0, 32.0)
	_cg_prev_btn.gui_input.connect(_on_cg_page_step.bind(-1))
	page.add_child(_cg_prev_btn)

	_cg_page_label = _make_label("CG 第 1 / 14 页", 15, Color(1.0, 0.94, 0.78, 1.0))
	_cg_page_label.position = Vector2(156.0, 14.0)
	_cg_page_label.size = Vector2(712.0, 24.0)
	_cg_page_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	page.add_child(_cg_page_label)

	_cg_next_btn = _make_btn("CgNextPageBtn", "下一页 ▶", 14)
	_cg_next_btn.position = Vector2(884.0, 10.0)
	_cg_next_btn.size = Vector2(116.0, 32.0)
	_cg_next_btn.gui_input.connect(_on_cg_page_step.bind(1))
	page.add_child(_cg_next_btn)

	for i in range(CG_PER_PAGE):
		var col := i % 4
		var row := int(i / 4)
		var card := Panel.new()
		card.name = "CgThumbCard_%d" % i
		card.position = Vector2(24.0 + float(col) * 248.0, 52.0 + float(row) * 144.0)
		card.size = Vector2(232.0, 136.0)
		card.mouse_filter = Control.MOUSE_FILTER_STOP
		var sb := StyleBoxFlat.new()
		sb.bg_color = Color(0.09, 0.12, 0.18, 0.92)
		sb.border_color = Color(0.55, 0.64, 0.80, 0.62)
		sb.set_border_width_all(1)
		sb.set_corner_radius_all(5)
		card.add_theme_stylebox_override("panel", sb)
		card.gui_input.connect(_on_cg_card_gui_input.bind(i))
		page.add_child(card)

		var tr := TextureRect.new()
		tr.position = Vector2(12.0, 4.0)
		tr.size = Vector2(208.0, 112.0)
		tr.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		tr.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		tr.mouse_filter = Control.MOUSE_FILTER_IGNORE
		card.add_child(tr)

		var lock_lbl := _make_label("LOCKED", 14, Color(0.52, 0.58, 0.70, 0.88))
		lock_lbl.position = Vector2(12.0, 4.0)
		lock_lbl.size = Vector2(208.0, 112.0)
		lock_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		lock_lbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		card.add_child(lock_lbl)

		var cap := _make_label("", 11, Color(0.88, 0.92, 0.98, 0.95))
		cap.position = Vector2(8.0, 116.0)
		cap.size = Vector2(216.0, 18.0)
		cap.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		card.add_child(cap)

		_cg_cards.append({
			"panel": card,
			"tex": tr,
			"lock": lock_lbl,
			"cap": cap,
			"group_idx": -1,
			"unlocked": false,
		})


func _build_bgm_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_bgm"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["bgm"] = page

	_bgm_prev_btn = _make_btn("BgmPrevPageBtn", "◀ 上一页", 14)
	_bgm_prev_btn.position = Vector2(24.0, 12.0)
	_bgm_prev_btn.size = Vector2(110.0, 32.0)
	_bgm_prev_btn.gui_input.connect(_on_bgm_page_step.bind(-1))
	page.add_child(_bgm_prev_btn)

	_bgm_page_label = _make_label("BGM 第 1 / 4 页（共 41 曲）", 15, Color(1.0, 0.94, 0.78, 1.0))
	_bgm_page_label.position = Vector2(144.0, 16.0)
	_bgm_page_label.size = Vector2(260.0, 24.0)
	page.add_child(_bgm_page_label)

	_bgm_now_label = _make_label("正在播放：--", 15, Color(0.68, 0.92, 1.0, 1.0))
	_bgm_now_label.position = Vector2(414.0, 16.0)
	_bgm_now_label.size = Vector2(334.0, 24.0)
	page.add_child(_bgm_now_label)

	_bgm_stop_btn = _make_btn("BgmStopBtn", "■ 停止播放", 14)
	_bgm_stop_btn.position = Vector2(758.0, 12.0)
	_bgm_stop_btn.size = Vector2(114.0, 32.0)
	_bgm_stop_btn.gui_input.connect(_on_bgm_stop_gui_input)
	page.add_child(_bgm_stop_btn)

	_bgm_next_btn = _make_btn("BgmNextPageBtn", "下一页 ▶", 14)
	_bgm_next_btn.position = Vector2(884.0, 12.0)
	_bgm_next_btn.size = Vector2(116.0, 32.0)
	_bgm_next_btn.gui_input.connect(_on_bgm_page_step.bind(1))
	page.add_child(_bgm_next_btn)

	# 固定 2×6 = 12 曲槽位复用（内嵌原盘贴图容器，优先展示 bgmsel2/bgmsel 贴图）
	for i in range(BGM_PER_PAGE):
		var col := int(i / 6)
		var row := i % 6
		var btn := _make_btn("BgmTrackBtn_%d" % i, "", 15)
		btn.position = Vector2(28.0 + float(col) * 492.0, 60.0 + float(row) * 68.0)
		btn.size = Vector2(476.0, 56.0)
		btn.alignment = HORIZONTAL_ALIGNMENT_LEFT
		btn.mouse_entered.connect(_on_bgm_row_hover.bind(i, true))
		btn.mouse_exited.connect(_on_bgm_row_hover.bind(i, false))
		btn.gui_input.connect(_on_bgm_row_gui_input.bind(i))
		var vis := _attach_btn_visual(btn)
		page.add_child(btn)
		_bgm_rows.append({
			"btn": btn,
			"visual": vis,
			"asset": "",
			"title": "",
			"unlocked": false,
			"playing": false,
			"hovered": false,
			"has_tex": false,
			"tex_n": null,
			"tex_h": null,
			"tex_a": null,
		})


func _build_movie_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_movie"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["movie"] = page

	_movie_header_label = _make_label("影片鉴赏（起播前强制清理未引用纹理，播完即刻释放解码器）", 15, Color(1.0, 0.94, 0.78, 1.0))
	_movie_header_label.position = Vector2(28.0, 14.0)
	_movie_header_label.size = Vector2(968.0, 26.0)
	page.add_child(_movie_header_label)

	for i in range(MOVIE_POOL_SIZE):
		var col := i % 3
		var row := int(i / 3)
		var btn := _make_btn("ExtraMovieBtn_%d" % i, "", 15)
		btn.position = Vector2(28.0 + float(col) * 328.0, 52.0 + float(row) * 84.0)
		btn.size = Vector2(312.0, 70.0)
		btn.visible = false
		btn.mouse_entered.connect(_on_movie_hover.bind(i, true))
		btn.mouse_exited.connect(_on_movie_hover.bind(i, false))
		btn.gui_input.connect(_on_movie_card_gui_input.bind(i))
		var vis := _attach_btn_visual(btn)
		var badge := _make_label("", 11, Color(0.76, 0.94, 1.0, 0.95))
		badge.position = Vector2(204.0, 48.0)
		badge.size = Vector2(102.0, 18.0)
		badge.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		badge.add_theme_color_override("font_outline_color", Color(0.03, 0.04, 0.08, 0.95))
		badge.add_theme_constant_override("outline_size", 2)
		badge.visible = false
		btn.add_child(badge)
		var title_lbl := _make_label("", 12, Color(1.0, 0.96, 0.84, 0.98))
		title_lbl.position = Vector2(6.0, 48.0)
		title_lbl.size = Vector2(194.0, 18.0)
		title_lbl.clip_text = true
		title_lbl.add_theme_color_override("font_outline_color", Color(0.03, 0.04, 0.08, 0.98))
		title_lbl.add_theme_constant_override("outline_size", 3)
		title_lbl.visible = false
		btn.add_child(title_lbl)
		page.add_child(btn)
		_movie_cards.append({
			"btn": btn,
			"visual": vis,
			"badge": badge,
			"title_lbl": title_lbl,
			"asset": "",
			"unlocked": false,
			"has_ogv": false,
			"hovered": false,
			"has_tex": false,
			"tex_n": null,
			"tex_h": null,
			"tex_l": null,
		})


func _build_recollection_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_recollection"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["recollection"] = page

	# 顶部动态分组按钮栏（支持 G1 5 女主、G2 8 组、G3 4 组）
	_rec_hero_hbox = HBoxContainer.new()
	var hbox := _rec_hero_hbox
	hbox.position = Vector2(24.0, 10.0)
	hbox.size = Vector2(976.0, 34.0)
	hbox.add_theme_constant_override("separation", 6)
	hbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
	page.add_child(hbox)

	for i in range(REC_HERO_POOL_SIZE):
		var hb := _make_btn("RecHeroBtn_%d" % i, "", 13)
		hb.custom_minimum_size = Vector2(98.0, 32.0)
		hb.visible = false
		hb.gui_input.connect(_on_rec_hero_gui_input.bind(i))
		hbox.add_child(hb)
		_rec_hero_btns.append(hb)

	# 分页栏（支持 15 段雄二 / 33 段短篇 / 42 幕正篇轻松翻页）
	_rec_prev_btn = _make_btn("RecPrevPageBtn", "◀ 上一页", 13)
	_rec_prev_btn.position = Vector2(24.0, 52.0)
	_rec_prev_btn.size = Vector2(106.0, 30.0)
	_rec_prev_btn.gui_input.connect(_on_rec_page_step.bind(-1))
	page.add_child(_rec_prev_btn)

	_rec_page_label = _make_label("剧情回想（独立沙箱硬锁存读档）", 14, Color(1.0, 0.92, 0.72, 1.0))
	_rec_page_label.position = Vector2(140.0, 56.0)
	_rec_page_label.size = Vector2(744.0, 22.0)
	_rec_page_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	page.add_child(_rec_page_label)

	_rec_next_btn = _make_btn("RecNextPageBtn", "下一页 ▶", 13)
	_rec_next_btn.position = Vector2(894.0, 52.0)
	_rec_next_btn.size = Vector2(106.0, 30.0)
	_rec_next_btn.gui_input.connect(_on_rec_page_step.bind(1))
	page.add_child(_rec_next_btn)

	# 固定 2×5 = 10 槽回想按钮池（优先渲染 EVB 汉化 scnselbtn01..06 / dave_select / ss_title 贴图）
	for i in range(REC_PER_PAGE):
		var col := i % 2
		var row := int(i / 2)
		var btn := _make_btn("RecSceneBtn_%d" % i, "", 15)
		btn.position = Vector2(24.0 + float(col) * 496.0, 92.0 + float(row) * 76.0)
		btn.size = Vector2(480.0, 66.0)
		btn.visible = false
		btn.mouse_entered.connect(_on_rec_card_hover.bind(i, true))
		btn.mouse_exited.connect(_on_rec_card_hover.bind(i, false))
		btn.gui_input.connect(_on_rec_card_gui_input.bind(i))
		var vis := _attach_btn_visual(btn)
		page.add_child(btn)
		_rec_cards.append({
			"btn": btn,
			"visual": vis,
			"script_name": "",
			"kaisou_id": 11,
			"unlocked": false,
			"hovered": false,
			"has_tex": false,
			"tex_n": null,
			"tex_h": null,
		})


func _build_hscene_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_hscene"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["hscene"] = page

	_hrec_hero_hbox = HBoxContainer.new()
	var hbox := _hrec_hero_hbox
	hbox.position = Vector2(24.0, 10.0)
	hbox.size = Vector2(976.0, 34.0)
	hbox.add_theme_constant_override("separation", 6)
	hbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
	page.add_child(hbox)

	for i in range(HREC_HERO_POOL_SIZE):
		var hb := _make_btn("HRecHeroBtn_%d" % i, "", 13)
		hb.custom_minimum_size = Vector2(108.0, 32.0)
		hb.visible = false
		hb.gui_input.connect(_on_hrec_hero_gui_input.bind(i))
		hbox.add_child(hb)
		_hrec_hero_btns.append(hb)

	_hrec_prev_btn = _make_btn("HRecPrevPageBtn", "◀ 上一页", 13)
	_hrec_prev_btn.position = Vector2(24.0, 52.0)
	_hrec_prev_btn.size = Vector2(106.0, 30.0)
	_hrec_prev_btn.gui_input.connect(_on_hrec_page_step.bind(-1))
	page.add_child(_hrec_prev_btn)

	_hrec_page_label = _make_label("H 回想（#540 独立沙箱：播完自动返回本页）", 14, Color(1.0, 0.88, 0.82, 1.0))
	_hrec_page_label.position = Vector2(140.0, 56.0)
	_hrec_page_label.size = Vector2(744.0, 22.0)
	_hrec_page_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	page.add_child(_hrec_page_label)

	_hrec_next_btn = _make_btn("HRecNextPageBtn", "下一页 ▶", 13)
	_hrec_next_btn.position = Vector2(894.0, 52.0)
	_hrec_next_btn.size = Vector2(106.0, 30.0)
	_hrec_next_btn.gui_input.connect(_on_hrec_page_step.bind(1))
	page.add_child(_hrec_next_btn)

	# 固定 4×2 = 8 格缩略图卡片池（优先渲染 cg_thum_* 原盘缩略图）
	for i in range(HREC_PER_PAGE):
		var col := i % 4
		var row := int(i / 4)
		var card := Panel.new()
		card.name = "HRecCard_%d" % i
		card.position = Vector2(24.0 + float(col) * 248.0, 96.0 + float(row) * 188.0)
		card.size = Vector2(232.0, 174.0)
		card.visible = false
		card.mouse_filter = Control.MOUSE_FILTER_STOP
		var sb := StyleBoxFlat.new()
		sb.bg_color = Color(0.10, 0.12, 0.19, 0.94)
		sb.border_color = Color(0.68, 0.62, 0.82, 0.68)
		sb.set_border_width_all(1)
		sb.set_corner_radius_all(6)
		card.add_theme_stylebox_override("panel", sb)
		card.gui_input.connect(_on_hrec_card_gui_input.bind(i))
		page.add_child(card)

		var tr := TextureRect.new()
		tr.position = Vector2(10.0, 8.0)
		tr.size = Vector2(212.0, 126.0)
		tr.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		tr.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		tr.mouse_filter = Control.MOUSE_FILTER_IGNORE
		card.add_child(tr)

		var lock_lbl := _make_label("🔒 未解锁", 14, Color(0.56, 0.60, 0.72, 0.90))
		lock_lbl.position = Vector2(10.0, 8.0)
		lock_lbl.size = Vector2(212.0, 126.0)
		lock_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		lock_lbl.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		card.add_child(lock_lbl)

		var cap := _make_label("", 12, Color(0.96, 0.94, 0.88, 0.98))
		cap.position = Vector2(8.0, 140.0)
		cap.size = Vector2(216.0, 28.0)
		cap.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		cap.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		cap.clip_text = true
		card.add_child(cap)

		_hrec_cards.append({
			"panel": card,
			"tex": tr,
			"lock": lock_lbl,
			"cap": cap,
			"script_name": "",
			"kaisou_id": 100,
			"unlocked": false,
		})


func _build_sysvoice_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_sysvoice"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["sysvoice"] = page

	_sv_now_label = _make_label("系统语音鉴赏（10 位角色 × 29 项事件，点击即播；已移除 PC 导出 WAV）", 15, Color(1.0, 0.94, 0.76, 1.0))
	_sv_now_label.position = Vector2(24.0, 10.0)
	_sv_now_label.size = Vector2(1070.0, 28.0)
	page.add_child(_sv_now_label)

	_sv_stop_btn = _make_btn("SysVoiceStopBtn", "■ 停止试听", 14)
	_sv_stop_btn.position = Vector2(1112.0, 8.0)
	_sv_stop_btn.size = Vector2(140.0, 32.0)
	_sv_stop_btn.gui_input.connect(_on_sysvoice_stop_gui_input)
	page.add_child(_sv_stop_btn)

	# 顶部 10 位角色选择按钮池（5 列 × 2 行，挂载 sys_secret 200..209 / 230..239 + 清晰中文名）
	for i in range(SYSVOICE_CHAR_POOL_SIZE):
		var col := i % 5
		var row := int(i / 5)
		var cbtn := _make_btn("SysVoiceGalleryChar_%d" % i, "", 14)
		cbtn.position = Vector2(24.0 + float(col) * 248.0, 48.0 + float(row) * 52.0)
		cbtn.size = Vector2(236.0, 44.0)
		cbtn.alignment = HORIZONTAL_ALIGNMENT_CENTER
		cbtn.gui_input.connect(_on_sysvoice_char_select_gui_input.bind(i))
		var vis := TextureRect.new()
		vis.name = "CharThumb"
		vis.position = Vector2(6.0, 4.0)
		vis.size = Vector2(44.0, 36.0)
		vis.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		vis.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		vis.mouse_filter = Control.MOUSE_FILTER_IGNORE
		vis.visible = false
		cbtn.add_child(vis)
		page.add_child(cbtn)
		_sv_char_slots.append({
			"btn": cbtn,
			"visual": vis,
			"tex_n": null,
			"tex_h": null,
			"has_tex": false,
		})

	# 下方 29 项系统语音事件试听池（5 列 × 6 行一屏直达，严禁 PC 导出）
	for ei in range(SYSVOICE_EVENT_POOL_SIZE):
		var col := ei % 5
		var row := int(ei / 5)
		var ebtn := _make_btn("SysVoiceEventBtn_%d" % ei, "", 14)
		ebtn.position = Vector2(24.0 + float(col) * 248.0, 162.0 + float(row) * 70.0)
		ebtn.size = Vector2(236.0, 60.0)
		ebtn.alignment = HORIZONTAL_ALIGNMENT_LEFT
		ebtn.gui_input.connect(_on_sysvoice_event_gui_input.bind(ei))
		page.add_child(ebtn)
		_sv_event_btns.append({
			"btn": ebtn,
			"event_id": "",
			"asset_name": "",
			"label": "",
		})


func setup(runtime_node: Node, audio_mgr: Node, logical_w: int = 1024, _logical_h: int = 576) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr
	_has_hscene_tab = false
	_has_cg_tabs = false
	_has_sysvoice_gallery = false
	_cg_tabs_meta = []
	_sysvoice_gallery = []
	if _runtime != null and _runtime.has_method("get_profile_metadata"):
		var meta: Dictionary = _runtime.call("get_profile_metadata")
		_has_hscene_tab = bool(meta.get("has_hscene_tab", false))
		_has_cg_tabs = bool(meta.get("has_cg_tabs", false))
		_has_sysvoice_gallery = bool(meta.get("has_sysvoice_gallery", false))
	if _has_cg_tabs and _runtime != null and _runtime.has_method("get_g3_cg_tabs"):
		_cg_tabs_meta = _runtime.call("get_g3_cg_tabs")
	if _has_sysvoice_gallery and _runtime != null and _runtime.has_method("get_g3_sysvoice_gallery"):
		_sysvoice_gallery = _runtime.call("get_g3_sysvoice_gallery")
	_apply_layout_preset(logical_w >= 1280)
	_sync_top_tab_layout()


func _apply_layout_preset(use_720p: bool) -> void:
	_is_720p_layout = use_720p
	var w := 1280.0 if use_720p else 1024.0
	var top_h := 56.0 if use_720p else 48.0
	var bot_h := 48.0 if use_720p else 40.0
	var body_h := (720.0 - top_h - bot_h) if use_720p else 488.0

	if _top_bar != null:
		_top_bar.size = Vector2(w, top_h)
	if _top_title_lbl != null:
		_top_title_lbl.position = Vector2(24.0, 12.0) if use_720p else Vector2(18.0, 10.0)
		_top_title_lbl.size = Vector2(236.0, 32.0) if use_720p else Vector2(204.0, 28.0)
		_top_title_lbl.add_theme_font_size_override("font_size", 24 if use_720p else 20)
	if _tabs_box != null:
		_tabs_box.position = Vector2(268.0, 10.0) if use_720p else Vector2(226.0, 8.0)
		_tabs_box.size = Vector2(842.0, 36.0) if use_720p else Vector2(648.0, 32.0)
		_tabs_box.add_theme_constant_override("separation", 8 if use_720p else 6)
	if _top_back_btn != null:
		_top_back_btn.position = Vector2(1122.0, 10.0) if use_720p else Vector2(884.0, 8.0)
		_top_back_btn.size = Vector2(134.0, 36.0) if use_720p else Vector2(122.0, 32.0)

	if _body_root != null:
		_body_root.position = Vector2(0.0, top_h)
		_body_root.size = Vector2(w, body_h)
	for pg in _pages.values():
		(pg as Control).size = Vector2(w, body_h)

	if _bot_bar != null:
		_bot_bar.position = Vector2(0.0, (720.0 - bot_h) if use_720p else 536.0)
		_bot_bar.size = Vector2(w, bot_h)
	if _status_label != null:
		_status_label.position = Vector2(24.0, 12.0) if use_720p else Vector2(20.0, 10.0)
		_status_label.size = Vector2(w - 48.0, 24.0 if use_720p else 22.0)
		_status_label.add_theme_font_size_override("font_size", 15 if use_720p else 13)

	if _cg_full_caption != null:
		_cg_full_caption.position = Vector2(24.0, 676.0) if use_720p else Vector2(18.0, 540.0)
		_cg_full_caption.size = Vector2(1060.0, 30.0) if use_720p else Vector2(820.0, 26.0)
	if _cg_full_close_btn != null:
		_cg_full_close_btn.position = Vector2(1118.0, 670.0) if use_720p else Vector2(896.0, 534.0)
		_cg_full_close_btn.size = Vector2(138.0, 36.0) if use_720p else Vector2(112.0, 32.0)

	# CG 页 576p / 720p 排布
	var cg_bar_y := (56.0 if _has_cg_tabs else 12.0) if use_720p else 10.0
	if _cg_tab_hbox != null:
		_cg_tab_hbox.visible = _has_cg_tabs
		_cg_tab_hbox.position = Vector2(28.0, 10.0)
		_cg_tab_hbox.size = Vector2(w - 56.0, 36.0)
	if _cg_prev_btn != null:
		_cg_prev_btn.position = Vector2(28.0 if use_720p else 24.0, cg_bar_y)
		_cg_prev_btn.size = Vector2(132.0 if use_720p else 116.0, 34.0 if use_720p else 32.0)
	if _cg_page_label != null:
		_cg_page_label.position = Vector2(176.0 if use_720p else 156.0, cg_bar_y + 4.0)
		_cg_page_label.size = Vector2(928.0 if use_720p else 712.0, 26.0 if use_720p else 24.0)
	if _cg_next_btn != null:
		_cg_next_btn.position = Vector2(1120.0 if use_720p else 884.0, cg_bar_y)
		_cg_next_btn.size = Vector2(132.0 if use_720p else 116.0, 34.0 if use_720p else 32.0)
	for i in range(_cg_cards.size()):
		var col := i % 4
		var row := int(i / 4)
		var c: Dictionary = _cg_cards[i]
		var card: Panel = c["panel"]
		var tr: TextureRect = c["tex"]
		var lock: Label = c["lock"]
		var cap: Label = c["cap"]
		if use_720p:
			var y0 := 102.0 if _has_cg_tabs else 58.0
			var row_step := 168.0 if _has_cg_tabs else 182.0
			var card_h := 158.0 if _has_cg_tabs else 170.0
			var tex_h := 128.0 if _has_cg_tabs else 140.0
			card.position = Vector2(28.0 + float(col) * 310.0, y0 + float(row) * row_step)
			card.size = Vector2(294.0, card_h)
			tr.position = Vector2(12.0, 6.0)
			tr.size = Vector2(270.0, tex_h)
			lock.position = tr.position
			lock.size = tr.size
			cap.position = Vector2(8.0, tex_h + 8.0)
			cap.size = Vector2(278.0, 20.0)
		else:
			card.position = Vector2(24.0 + float(col) * 248.0, 52.0 + float(row) * 144.0)
			card.size = Vector2(232.0, 136.0)
			tr.position = Vector2(12.0, 4.0)
			tr.size = Vector2(208.0, 112.0)
			lock.position = tr.position
			lock.size = tr.size
			cap.position = Vector2(8.0, 116.0)
			cap.size = Vector2(216.0, 18.0)

	# BGM 页 576p / 720p 排布
	if _bgm_prev_btn != null:
		_bgm_prev_btn.position = Vector2(28.0 if use_720p else 24.0, 14.0 if use_720p else 12.0)
		_bgm_prev_btn.size = Vector2(132.0 if use_720p else 110.0, 36.0 if use_720p else 32.0)
	if _bgm_page_label != null:
		_bgm_page_label.position = Vector2(174.0 if use_720p else 144.0, 20.0 if use_720p else 16.0)
		_bgm_page_label.size = Vector2(310.0 if use_720p else 260.0, 26.0 if use_720p else 24.0)
	if _bgm_now_label != null:
		_bgm_now_label.position = Vector2(496.0 if use_720p else 414.0, 20.0 if use_720p else 16.0)
		_bgm_now_label.size = Vector2(464.0 if use_720p else 334.0, 26.0 if use_720p else 24.0)
	if _bgm_stop_btn != null:
		_bgm_stop_btn.position = Vector2(972.0 if use_720p else 758.0, 14.0 if use_720p else 12.0)
		_bgm_stop_btn.size = Vector2(134.0 if use_720p else 114.0, 36.0 if use_720p else 32.0)
	if _bgm_next_btn != null:
		_bgm_next_btn.position = Vector2(1120.0 if use_720p else 884.0, 14.0 if use_720p else 12.0)
		_bgm_next_btn.size = Vector2(132.0 if use_720p else 116.0, 36.0 if use_720p else 32.0)
	for i in range(_bgm_rows.size()):
		var col := int(i / 6)
		var row := i % 6
		var bbtn: Button = _bgm_rows[i]["btn"]
		if use_720p:
			bbtn.position = Vector2(28.0 + float(col) * 624.0, 68.0 + float(row) * 88.0)
			bbtn.size = Vector2(600.0, 74.0)
			bbtn.add_theme_font_size_override("font_size", 18)
		else:
			bbtn.position = Vector2(28.0 + float(col) * 492.0, 60.0 + float(row) * 68.0)
			bbtn.size = Vector2(476.0, 56.0)
			bbtn.add_theme_font_size_override("font_size", 15)

	# 影片页 576p (3 列) / 720p (4 列 × 3 行展示 12 项大卡)
	if _movie_header_label != null:
		_movie_header_label.position = Vector2(28.0, 14.0)
		_movie_header_label.size = Vector2(w - 56.0, 28.0)
	for i in range(_movie_cards.size()):
		var mc: Dictionary = _movie_cards[i]
		var mbtn: Button = mc["btn"]
		var badge: Label = mc["badge"]
		var tlbl: Label = mc["title_lbl"]
		if use_720p:
			var col := i % 4
			var row := int(i / 4)
			mbtn.position = Vector2(28.0 + float(col) * 310.0, 56.0 + float(row) * 182.0)
			mbtn.size = Vector2(294.0, 166.0)
			tlbl.position = Vector2(8.0, 138.0)
			tlbl.size = Vector2(180.0, 22.0)
			badge.position = Vector2(188.0, 138.0)
			badge.size = Vector2(98.0, 22.0)
		else:
			var col := i % 3
			var row := int(i / 3)
			mbtn.position = Vector2(28.0 + float(col) * 328.0, 52.0 + float(row) * 84.0)
			mbtn.size = Vector2(312.0, 70.0)
			tlbl.position = Vector2(6.0, 48.0)
			tlbl.size = Vector2(194.0, 18.0)
			badge.position = Vector2(204.0, 48.0)
			badge.size = Vector2(102.0, 18.0)

	# 剧情回想页 576p / 720p 排布
	if _rec_hero_hbox != null:
		_rec_hero_hbox.position = Vector2(28.0 if use_720p else 24.0, 12.0 if use_720p else 10.0)
		_rec_hero_hbox.size = Vector2(w - 56.0 if use_720p else 976.0, 38.0 if use_720p else 34.0)
	if _rec_prev_btn != null:
		_rec_prev_btn.position = Vector2(28.0 if use_720p else 24.0, 60.0 if use_720p else 52.0)
		_rec_prev_btn.size = Vector2(126.0 if use_720p else 106.0, 34.0 if use_720p else 30.0)
	if _rec_page_label != null:
		_rec_page_label.position = Vector2(168.0 if use_720p else 140.0, 64.0 if use_720p else 56.0)
		_rec_page_label.size = Vector2(944.0 if use_720p else 744.0, 26.0 if use_720p else 22.0)
	if _rec_next_btn != null:
		_rec_next_btn.position = Vector2(1126.0 if use_720p else 894.0, 60.0 if use_720p else 52.0)
		_rec_next_btn.size = Vector2(126.0 if use_720p else 106.0, 34.0 if use_720p else 30.0)
	for i in range(_rec_cards.size()):
		var col := i % 2
		var row := int(i / 2)
		var rbtn: Button = _rec_cards[i]["btn"]
		if use_720p:
			rbtn.position = Vector2(28.0 + float(col) * 624.0, 108.0 + float(row) * 98.0)
			rbtn.size = Vector2(600.0, 86.0)
			rbtn.add_theme_font_size_override("font_size", 17)
		else:
			rbtn.position = Vector2(24.0 + float(col) * 496.0, 92.0 + float(row) * 76.0)
			rbtn.size = Vector2(480.0, 66.0)
			rbtn.add_theme_font_size_override("font_size", 15)

	# H 回想页 576p / 720p 排布
	if _hrec_hero_hbox != null:
		_hrec_hero_hbox.position = Vector2(28.0 if use_720p else 24.0, 12.0 if use_720p else 10.0)
		_hrec_hero_hbox.size = Vector2(w - 56.0 if use_720p else 976.0, 38.0 if use_720p else 34.0)
	if _hrec_prev_btn != null:
		_hrec_prev_btn.position = Vector2(28.0 if use_720p else 24.0, 60.0 if use_720p else 52.0)
		_hrec_prev_btn.size = Vector2(126.0 if use_720p else 106.0, 34.0 if use_720p else 30.0)
	if _hrec_page_label != null:
		_hrec_page_label.position = Vector2(168.0 if use_720p else 140.0, 64.0 if use_720p else 56.0)
		_hrec_page_label.size = Vector2(944.0 if use_720p else 744.0, 26.0 if use_720p else 22.0)
	if _hrec_next_btn != null:
		_hrec_next_btn.position = Vector2(1126.0 if use_720p else 894.0, 60.0 if use_720p else 52.0)
		_hrec_next_btn.size = Vector2(126.0 if use_720p else 106.0, 34.0 if use_720p else 30.0)
	for i in range(_hrec_cards.size()):
		var col := i % 4
		var row := int(i / 4)
		var hc: Dictionary = _hrec_cards[i]
		var hpanel: Panel = hc["panel"]
		var htr: TextureRect = hc["tex"]
		var hlock: Label = hc["lock"]
		var hcap: Label = hc["cap"]
		if use_720p:
			hpanel.position = Vector2(28.0 + float(col) * 310.0, 110.0 + float(row) * 246.0)
			hpanel.size = Vector2(294.0, 228.0)
			htr.position = Vector2(12.0, 10.0)
			htr.size = Vector2(270.0, 166.0)
			hlock.position = htr.position
			hlock.size = htr.size
			hcap.position = Vector2(10.0, 184.0)
			hcap.size = Vector2(274.0, 34.0)
		else:
			hpanel.position = Vector2(24.0 + float(col) * 248.0, 96.0 + float(row) * 188.0)
			hpanel.size = Vector2(232.0, 174.0)
			htr.position = Vector2(10.0, 8.0)
			htr.size = Vector2(212.0, 126.0)
			hlock.position = htr.position
			hlock.size = htr.size
			hcap.position = Vector2(8.0, 140.0)
			hcap.size = Vector2(216.0, 28.0)


func _sync_top_tab_layout() -> void:
	if _tab_buttons.has("hscene"):
		(_tab_buttons["hscene"] as Button).visible = _has_hscene_tab
	if _tab_buttons.has("sysvoice"):
		(_tab_buttons["sysvoice"] as Button).visible = _has_sysvoice_gallery
	if _tab_buttons.has("recollection"):
		(_tab_buttons["recollection"] as Button).text = "剧情回想" if _has_hscene_tab else "场景回想"
	var vis_cnt := 4 + (1 if _has_hscene_tab else 0) + (1 if _has_sysvoice_gallery else 0)
	var w := (130.0 if vis_cnt >= 6 else 148.0) if _is_720p_layout else (122.0 if _has_hscene_tab else 140.0)
	var h := 36.0 if _is_720p_layout else 32.0
	for tb in _tab_buttons.values():
		(tb as Button).custom_minimum_size = Vector2(w, h)


func open_panel(initial_tab: String = "", preserve_state: bool = false) -> void:
	if _runtime == null:
		return
	_catalog = _runtime.call("get_extra_catalog")
	_has_hscene_tab = bool(_catalog.get("has_hscene_tab", _has_hscene_tab))
	_sync_top_tab_layout()
	_rebuild_dynamic_hero_groups()

	if not preserve_state:
		_cg_tab_idx = 0
		_cg_page = 0
		_bgm_page = 0
		_rec_hero_idx = 0
		_rec_page = 0
		_hrec_hero_idx = 0
		_hrec_page = 0
		_sysvoice_char_idx = 0
		_active_tab = initial_tab if not initial_tab.is_empty() else "cg"
	elif not initial_tab.is_empty():
		_active_tab = initial_tab

	if _active_tab == "hscene" and not _has_hscene_tab:
		_active_tab = "recollection"
	if _active_tab == "sysvoice" and not _has_sysvoice_gallery:
		_active_tab = "cg"

	if _cg_tab_hbox != null:
		_cg_tab_hbox.visible = _has_cg_tabs and not _cg_tabs_meta.is_empty()
		for ti in range(_cg_tab_btns.size()):
			if ti < _cg_tabs_meta.size() and _cg_tabs_meta[ti] is Dictionary:
				var tm: Dictionary = _cg_tabs_meta[ti]
				_cg_tab_btns[ti].text = "%s (%d组)" % [str(tm.get("label", "")), int(tm.get("cg_count", 0))]
				_cg_tab_btns[ti].visible = true
			else:
				_cg_tab_btns[ti].visible = false

	visible = true
	_cg_full_overlay.visible = false
	_cg_full_active = false
	_cg_full_tex.texture = null
	_update_status_bar()
	switch_tab(_active_tab)


func _rebuild_dynamic_hero_groups() -> void:
	_rec_hero_groups.clear()
	var seen_rec := {}
	for rc in _catalog.get("recollections", []):
		if rc is Dictionary:
			var g := str(rc.get("hero_group", "")).strip_edges()
			if not g.is_empty() and not seen_rec.has(g):
				seen_rec[g] = true
				_rec_hero_groups.append(g)
	if _rec_hero_groups.is_empty():
		_rec_hero_groups = ["由美子", "天音", "满", "莳菜", "幸"]
	var rec_btn_w := 112.0 if _rec_hero_groups.size() <= 7 else 92.0
	for i in range(_rec_hero_btns.size()):
		if i < _rec_hero_groups.size():
			_rec_hero_btns[i].text = _rec_hero_groups[i]
			_rec_hero_btns[i].custom_minimum_size = Vector2(rec_btn_w, 32.0)
			_rec_hero_btns[i].visible = true
		else:
			_rec_hero_btns[i].visible = false

	_hrec_hero_groups.clear()
	var seen_h := {}
	for hc in _catalog.get("h_recollections", []):
		if hc is Dictionary:
			var hg := str(hc.get("hero_group", "")).strip_edges()
			if not hg.is_empty() and not seen_h.has(hg):
				seen_h[hg] = true
				_hrec_hero_groups.append(hg)
	for i in range(_hrec_hero_btns.size()):
		if i < _hrec_hero_groups.size():
			_hrec_hero_btns[i].text = _hrec_hero_groups[i]
			_hrec_hero_btns[i].custom_minimum_size = Vector2(114.0, 32.0)
			_hrec_hero_btns[i].visible = true
		else:
			_hrec_hero_btns[i].visible = false


func close_panel() -> void:
	visible = false
	_close_cg_fullscreen(false)
	release_all_page_textures()
	if _runtime != null and _runtime.has_method("purge_unused_textures"):
		_runtime.call("purge_unused_textures")


func release_all_cg_textures() -> void:
	for c in _cg_cards:
		(c["tex"] as TextureRect).texture = null
	if _cg_full_tex != null:
		_cg_full_tex.texture = null


func release_all_page_textures() -> void:
	release_all_cg_textures()
	for r in _bgm_rows:
		(r["visual"] as TextureRect).texture = null
		(r["visual"] as TextureRect).visible = false
		r["tex_n"] = null
		r["tex_h"] = null
		r["tex_a"] = null
		r["has_tex"] = false
	for m in _movie_cards:
		(m["visual"] as TextureRect).texture = null
		(m["visual"] as TextureRect).visible = false
		m["tex_n"] = null
		m["tex_h"] = null
		m["tex_l"] = null
		m["has_tex"] = false
	for rc in _rec_cards:
		(rc["visual"] as TextureRect).texture = null
		(rc["visual"] as TextureRect).visible = false
		rc["tex_n"] = null
		rc["tex_h"] = null
		rc["has_tex"] = false
	for hc in _hrec_cards:
		(hc["tex"] as TextureRect).texture = null
	for sc in _sv_char_slots:
		(sc["visual"] as TextureRect).texture = null
		(sc["visual"] as TextureRect).visible = false
		sc["tex_n"] = null
		sc["tex_h"] = null
		sc["has_tex"] = false
	if _audio_mgr != null and _audio_mgr.has_method("stop_sysvoice"):
		_audio_mgr.call("stop_sysvoice")


func switch_tab(tab_id: String) -> void:
	if not _pages.has(tab_id) or (tab_id == "hscene" and not _has_hscene_tab) or (tab_id == "sysvoice" and not _has_sysvoice_gallery):
		tab_id = "cg"
	release_all_page_textures()
	_active_tab = tab_id
	for tid in _pages.keys():
		(_pages[tid] as Control).visible = (tid == tab_id)
	for tid in _tab_buttons.keys():
		_style_btn(_tab_buttons[tid], tid == tab_id)
	match tab_id:
		"cg":
			_refresh_cg_page()
		"recollection":
			_refresh_recollection_page()
		"hscene":
			_refresh_hscene_page()
		"bgm":
			_refresh_bgm_page()
		"movie":
			_refresh_movie_page()
		"sysvoice":
			_refresh_sysvoice_page()


func _update_status_bar() -> void:
	var cg_groups: Array = _catalog.get("cg_groups", [])
	var cg_vars := int(_catalog.get("cg_total_variants", 0))
	var bgms: Array = _catalog.get("bgm_tracks", [])
	var movies: Array = _catalog.get("movies", [])
	var recs: Array = _catalog.get("recollections", [])
	var hrecs: Array = _catalog.get("h_recollections", [])
	var preview := bool(_catalog.get("preview_unlock_all", false))
	var mode_tag := "【鉴赏全解锁预览已开启（不修改真实进度）】" if preview else "【真实进度模式】"
	if _has_hscene_tab:
		_status_label.text = "%s  CG: %d组/%d差分 | 剧情回想: %d段 | H回想: %d段 | BGM: %d曲 | 影片: %d条" % [
			mode_tag, cg_groups.size(), cg_vars, recs.size(), hrecs.size(), bgms.size(), movies.size()
		]
	else:
		_status_label.text = "%s  CG: %d组/%d差分 | BGM: %d曲 | 影片: %d条 | 回想: %d段" % [
			mode_tag, cg_groups.size(), cg_vars, bgms.size(), movies.size(), recs.size()
		]


func _load_ui_tex(asset_name: String, entry_id: int) -> Texture2D:
	if _runtime == null or asset_name.is_empty() or entry_id < 0 or not _runtime.has_method("load_ui_hg3_entry"):
		return null
	var res: Dictionary = _runtime.call("load_ui_hg3_entry", asset_name, entry_id)
	if bool(res.get("ok", false)):
		return res.get("texture", null)
	return null


func _get_active_cg_slice_bounds() -> Dictionary:
	var groups: Array = _catalog.get("cg_groups", [])
	if _has_cg_tabs and not _cg_tabs_meta.is_empty():
		_cg_tab_idx = clampi(_cg_tab_idx, 0, _cg_tabs_meta.size() - 1)
		var tm: Dictionary = _cg_tabs_meta[_cg_tab_idx]
		var s := clampi(int(tm.get("cg_start_index", 0)), 0, groups.size())
		var cnt := clampi(int(tm.get("cg_count", groups.size() - s)), 0, groups.size() - s)
		return {"start": s, "count": cnt, "label": str(tm.get("label", ""))}
	return {"start": 0, "count": groups.size(), "label": ""}


func _refresh_cg_page() -> void:
	release_all_cg_textures()
	var groups: Array = _catalog.get("cg_groups", [])
	var bounds := _get_active_cg_slice_bounds()
	var slice_start: int = int(bounds["start"])
	var slice_count: int = int(bounds["count"])
	var slice_label: String = str(bounds["label"])

	if _has_cg_tabs and not _cg_tabs_meta.is_empty():
		for ti in range(mini(_cg_tabs_meta.size(), _cg_tab_btns.size())):
			_style_btn(_cg_tab_btns[ti], ti == _cg_tab_idx)

	var total_pages := maxi(1, int(ceil(float(slice_count) / float(CG_PER_PAGE))))
	_cg_page = clampi(_cg_page, 0, total_pages - 1)
	if not slice_label.is_empty():
		_cg_page_label.text = "CG 鉴赏 · %s 第 %d / %d 页（本篇 %d 组 | 全作 %d 组 / %d 差分）" % [
			slice_label, _cg_page + 1, total_pages, slice_count, groups.size(), int(_catalog.get("cg_total_variants", 0))
		]
	else:
		_cg_page_label.text = "CG 鉴赏 第 %d / %d 页（共 %d 组 / %d 差分）" % [
			_cg_page + 1, total_pages, groups.size(), int(_catalog.get("cg_total_variants", 0))
		]

	var local_start := _cg_page * CG_PER_PAGE
	var thumb_w := 268 if _is_720p_layout else 208
	var thumb_h := 151 if _is_720p_layout else 117
	for i in range(CG_PER_PAGE):
		var c: Dictionary = _cg_cards[i]
		var local_idx := local_start + i
		var gidx := slice_start + local_idx
		var panel: Panel = c["panel"]
		var tr: TextureRect = c["tex"]
		var lock: Label = c["lock"]
		var cap: Label = c["cap"]
		if local_idx < slice_count and gidx < groups.size() and groups[gidx] is Dictionary:
			var g: Dictionary = groups[gidx]
			var unlocked := bool(g.get("unlocked", false))
			var base_name := str(g.get("base_name", ""))
			var vars: PackedStringArray = g.get("variants", PackedStringArray())
			panel.visible = true
			c["group_idx"] = gidx
			c["unlocked"] = unlocked
			cap.text = "#%03d %s (%d差分)" % [gidx + 1, base_name, vars.size()]
			if unlocked and _runtime != null:
				var tex: Texture2D = _runtime.call("load_cg_thumbnail_texture", base_name, thumb_w, thumb_h)
				if tex == null and vars.size() > 0:
					tex = _runtime.call("load_cg_thumbnail_texture", str(vars[0]), thumb_w, thumb_h)
				tr.texture = tex
				lock.visible = (tex == null)
				lock.text = "LOADING FAIL" if tex == null else ""
			else:
				tr.texture = null
				lock.visible = true
				lock.text = "未解锁"
		else:
			panel.visible = false
			c["group_idx"] = -1
			c["unlocked"] = false
			tr.texture = null


func open_cg_group_fullscreen(group_idx: int) -> bool:
	var groups: Array = _catalog.get("cg_groups", [])
	if group_idx < 0 or group_idx >= groups.size():
		return false
	var g: Dictionary = groups[group_idx]
	if not bool(g.get("unlocked", false)):
		return false
	var all_vars: PackedStringArray = g.get("variants", PackedStringArray())
	var var_flags: Array = g.get("unlocked_variants", [])
	var playable := PackedStringArray()
	for i in range(all_vars.size()):
		if i < var_flags.size() and bool(var_flags[i]):
			playable.append(all_vars[i])
	if playable.is_empty():
		var bn := str(g.get("base_name", ""))
		if not bn.is_empty():
			playable.append(bn)
	if playable.is_empty():
		return false

	_cg_full_group_base = str(g.get("base_name", ""))
	_cg_full_variants = playable
	_cg_full_variant_idx = 0
	_cg_full_overlay.visible = true
	_cg_full_active = true
	return _display_current_cg_variant()


func _display_current_cg_variant() -> bool:
	if _runtime == null or _cg_full_variant_idx < 0 or _cg_full_variant_idx >= _cg_full_variants.size():
		return false
	_cg_full_tex.texture = null
	var vname := str(_cg_full_variants[_cg_full_variant_idx])
	var res: Dictionary = _runtime.call("load_cg_fullscreen_texture", vname)
	if bool(res.get("ok", false)):
		_cg_full_tex.texture = res.get("texture", null)
		_cg_viewed_count += 1
		_cg_full_caption.text = "%s  [%d / %d] (%dx%d)  — 点击画面切换下一差分" % [
			vname,
			_cg_full_variant_idx + 1,
			_cg_full_variants.size(),
			int(res.get("pixel_w", 0)),
			int(res.get("pixel_h", 0)),
		]
		return true
	return false


func advance_cg_fullscreen_variant() -> bool:
	if not _cg_full_active:
		return false
	if _cg_full_variant_idx + 1 < _cg_full_variants.size():
		_cg_full_variant_idx += 1
		return _display_current_cg_variant()
	_close_cg_fullscreen(true)
	return false


func _close_cg_fullscreen(purge: bool) -> void:
	_cg_full_active = false
	if _cg_full_overlay != null:
		_cg_full_overlay.visible = false
	if _cg_full_tex != null:
		_cg_full_tex.texture = null
	if purge and _runtime != null and _runtime.has_method("purge_unused_textures"):
		_runtime.call("purge_unused_textures")


func _refresh_bgm_page() -> void:
	var tracks: Array = _catalog.get("bgm_tracks", [])
	var total_pages := maxi(1, int(ceil(float(tracks.size()) / float(BGM_PER_PAGE))))
	_bgm_page = clampi(_bgm_page, 0, total_pages - 1)
	_bgm_page_label.text = "BGM 第 %d / %d 页（共 %d 曲）" % [_bgm_page + 1, total_pages, tracks.size()]
	var cur_bgm := str(_audio_mgr.call("get_current_bgm_name")) if _audio_mgr != null else ""
	_bgm_now_label.text = "正在播放：%s" % (cur_bgm if not cur_bgm.is_empty() else "已停止")

	var start := _bgm_page * BGM_PER_PAGE
	for i in range(BGM_PER_PAGE):
		var r: Dictionary = _bgm_rows[i]
		var btn: Button = r["btn"]
		var vis: TextureRect = r["visual"]
		r["hovered"] = false
		r["tex_n"] = null
		r["tex_h"] = null
		r["tex_a"] = null
		r["has_tex"] = false
		vis.texture = null
		vis.visible = false

		var tidx := start + i
		if tidx < tracks.size() and tracks[tidx] is Dictionary:
			var tr: Dictionary = tracks[tidx]
			var asset := str(tr.get("asset_name", ""))
			var title := str(tr.get("title", asset))
			var unlocked := bool(tr.get("unlocked", false))
			var playing := (asset == cur_bgm)
			r["asset"] = asset
			r["title"] = title
			r["unlocked"] = unlocked
			r["playing"] = playing
			btn.visible = true
			btn.disabled = not unlocked
			_style_btn(btn, playing)

			# 实测原盘 bgmsel2/bgmsel/sys_bgmthum 均为不透明日文曲名贴图，BGM 列表统一使用原生深蓝高亮中文文本按钮；
			var hg3_asset := str(tr.get("btn_hg3_asset", "")).to_lower()
			var allow_bgm_tex := unlocked and not hg3_asset.is_empty() and hg3_asset != "bgmsel" and hg3_asset != "bgmsel2" and hg3_asset != "sys_bgmthum"
			if allow_bgm_tex:
				var tn := _load_ui_tex(hg3_asset, int(tr.get("btn_entry_normal", -1)))
				var th := _load_ui_tex(hg3_asset, int(tr.get("btn_entry_hover", -1)))
				var ta := _load_ui_tex(hg3_asset, int(tr.get("btn_entry_active", -1)))
				if tn != null:
					r["tex_n"] = tn
					r["tex_h"] = th if th != null else tn
					r["tex_a"] = ta if ta != null else r["tex_h"]
					r["has_tex"] = true

			if bool(r["has_tex"]):
				btn.text = ""
				vis.visible = true
				_update_bgm_row_visual(i)
			else:
				if unlocked:
					btn.text = ("  ▶ %s  [播放中]" % title) if playing else ("  ♪ %s" % title)
				else:
					btn.text = "  🔒 ??? (%s)" % asset
		else:
			btn.visible = false


func _on_bgm_row_hover(idx: int, hovered: bool) -> void:
	if idx < 0 or idx >= _bgm_rows.size():
		return
	_bgm_rows[idx]["hovered"] = hovered
	_update_bgm_row_visual(idx)


func _update_bgm_row_visual(idx: int) -> void:
	var r: Dictionary = _bgm_rows[idx]
	if not bool(r["has_tex"]):
		return
	var vis: TextureRect = r["visual"]
	if bool(r["playing"]):
		vis.texture = r["tex_a"]
	elif bool(r["hovered"]):
		vis.texture = r["tex_h"]
	else:
		vis.texture = r["tex_n"]


func _refresh_movie_page() -> void:
	var movies: Array = _catalog.get("movies", [])
	if _movie_header_label != null:
		_movie_header_label.text = "影片鉴赏（共 %d 条 .ogv，起播前强制清理未引用纹理，播完即刻释放解码器）" % movies.size()

	for i in range(MOVIE_POOL_SIZE):
		var c: Dictionary = _movie_cards[i]
		var btn: Button = c["btn"]
		var vis: TextureRect = c["visual"]
		var badge: Label = c["badge"]
		var tlbl: Label = c["title_lbl"]
		c["hovered"] = false
		c["tex_n"] = null
		c["tex_h"] = null
		c["tex_l"] = null
		c["has_tex"] = false
		vis.texture = null
		vis.visible = false
		badge.visible = false
		tlbl.visible = false

		if i < movies.size() and movies[i] is Dictionary:
			var mv: Dictionary = movies[i]
			var asset := str(mv.get("asset_name", ""))
			var title := str(mv.get("title", asset))
			var unlocked := bool(mv.get("unlocked", false))
			var has_ogv := bool(mv.get("has_ogv", false))
			c["asset"] = asset
			c["unlocked"] = unlocked
			c["has_ogv"] = has_ogv
			btn.visible = true
			btn.disabled = not unlocked

			var hg3_asset := str(mv.get("btn_hg3_asset", ""))
			if not hg3_asset.is_empty():
				var tn := _load_ui_tex(hg3_asset, int(mv.get("btn_entry_normal", -1)))
				var th := _load_ui_tex(hg3_asset, int(mv.get("btn_entry_hover", -1)))
				var tl := _load_ui_tex(hg3_asset, int(mv.get("btn_entry_locked", -1)))
				if (unlocked and tn != null) or ((not unlocked) and tl != null):
					c["tex_n"] = tn
					c["tex_h"] = th if th != null else tn
					c["tex_l"] = tl if tl != null else tn
					c["has_tex"] = true

			if bool(c["has_tex"]):
				btn.text = ""
				vis.visible = true
				badge.visible = unlocked
				var seq_tag := " [3段连播]" if asset == "blam001_fl" else ""
				badge.text = "[.ogv 就绪]" if has_ogv else "[待转码 .ogv]"
				if hg3_asset.to_lower() == "sys_movie_thum":
					tlbl.visible = true
					tlbl.text = ("%s%s" % [title, seq_tag]) if unlocked else "🔒 未解锁影片"
				_update_movie_visual(i)
			else:
				if unlocked:
					var seq_hint := " · 三段连播" if asset == "blam001_fl" else ""
					btn.text = "%02d. %s%s\n[%s]" % [i + 1, title, seq_hint, "可播放 .ogv" if has_ogv else "缺少 .ogv"]
				else:
					btn.text = "%02d. ???（未解锁）" % (i + 1)
		else:
			btn.visible = false


func _on_movie_hover(idx: int, hovered: bool) -> void:
	if idx < 0 or idx >= _movie_cards.size():
		return
	_movie_cards[idx]["hovered"] = hovered
	_update_movie_visual(idx)


func _update_movie_visual(idx: int) -> void:
	var c: Dictionary = _movie_cards[idx]
	if not bool(c["has_tex"]):
		return
	var vis: TextureRect = c["visual"]
	if not bool(c["unlocked"]):
		vis.texture = c["tex_l"]
	elif bool(c["hovered"]):
		vis.texture = c["tex_h"]
	else:
		vis.texture = c["tex_n"]


func _get_filtered_recollections() -> Array:
	var target_hero := _rec_hero_groups[clampi(_rec_hero_idx, 0, maxi(_rec_hero_groups.size() - 1, 0))]
	var all_recs: Array = _catalog.get("recollections", [])
	var filtered: Array = []
	for rc in all_recs:
		if rc is Dictionary and str(rc.get("hero_group", "")) == target_hero:
			filtered.append(rc)
	return filtered


func _refresh_recollection_page() -> void:
	_rec_hero_idx = clampi(_rec_hero_idx, 0, maxi(_rec_hero_groups.size() - 1, 0))
	for i in range(_rec_hero_groups.size()):
		if i < _rec_hero_btns.size():
			_style_btn(_rec_hero_btns[i], i == _rec_hero_idx)

	var filtered := _get_filtered_recollections()
	var total_pages := maxi(1, int(ceil(float(filtered.size()) / float(REC_PER_PAGE))))
	_rec_page = clampi(_rec_page, 0, total_pages - 1)
	var hero_name := _rec_hero_groups[_rec_hero_idx] if not _rec_hero_groups.is_empty() else ""
	_rec_page_label.text = "%s — 第 %d / %d 页（本组 %d 段，独立沙箱硬锁存读档）" % [
		hero_name, _rec_page + 1, total_pages, filtered.size()
	]

	var start := _rec_page * REC_PER_PAGE
	for i in range(REC_PER_PAGE):
		var c: Dictionary = _rec_cards[i]
		var btn: Button = c["btn"]
		var vis: TextureRect = c["visual"]
		c["hovered"] = false
		c["tex_n"] = null
		c["tex_h"] = null
		c["has_tex"] = false
		vis.texture = null
		vis.visible = false

		var ridx := start + i
		if ridx < filtered.size():
			var rc: Dictionary = filtered[ridx]
			var unlocked := bool(rc.get("unlocked", false))
			c["script_name"] = str(rc.get("script_name", ""))
			c["kaisou_id"] = int(rc.get("kaisou_id", 11))
			c["unlocked"] = unlocked
			btn.visible = true
			btn.disabled = not unlocked

			# 优先渲染原盘/EVB 汉化贴图按钮；第三部原盘未汉化文字贴图（sys_scenethum_* / sys_daveselect）保留中文标题按钮避免日文覆盖
			var hg3_asset := str(rc.get("btn_hg3_asset", ""))
			var hg3_lo := hg3_asset.to_lower()
			var allow_rec_tex := unlocked and not hg3_asset.is_empty() and (not hg3_lo.begins_with("sys_scenethum")) and hg3_lo != "sys_daveselect"
			if allow_rec_tex:
				var tn := _load_ui_tex(hg3_asset, int(rc.get("btn_entry_normal", -1)))
				var th := _load_ui_tex(hg3_asset, int(rc.get("btn_entry_hover", -1)))
				if tn != null:
					c["tex_n"] = tn
					c["tex_h"] = th if th != null else tn
					c["has_tex"] = true

			if bool(c["has_tex"]):
				btn.text = ""
				vis.texture = c["tex_n"]
				vis.visible = true
			else:
				btn.text = ("%s\n脚本: %s  (kaisou=%d)" % [str(rc.get("title", "")), str(c["script_name"]), int(c["kaisou_id"])]) if unlocked else "🔒 未解锁回想"
		else:
			btn.visible = false


func _on_rec_card_hover(idx: int, hovered: bool) -> void:
	if idx < 0 or idx >= _rec_cards.size():
		return
	var c: Dictionary = _rec_cards[idx]
	c["hovered"] = hovered
	if bool(c["has_tex"]):
		(c["visual"] as TextureRect).texture = c["tex_h"] if hovered else c["tex_n"]


func _get_filtered_h_recollections() -> Array:
	if _hrec_hero_groups.is_empty():
		return []
	var target_hero := _hrec_hero_groups[clampi(_hrec_hero_idx, 0, _hrec_hero_groups.size() - 1)]
	var all_hrecs: Array = _catalog.get("h_recollections", [])
	var filtered: Array = []
	for hc in all_hrecs:
		if hc is Dictionary and str(hc.get("hero_group", "")) == target_hero:
			filtered.append(hc)
	return filtered


func _refresh_hscene_page() -> void:
	if _hrec_hero_groups.is_empty():
		for hc in _hrec_cards:
			(hc["panel"] as Panel).visible = false
		return
	_hrec_hero_idx = clampi(_hrec_hero_idx, 0, _hrec_hero_groups.size() - 1)
	for i in range(_hrec_hero_groups.size()):
		if i < _hrec_hero_btns.size():
			_style_btn(_hrec_hero_btns[i], i == _hrec_hero_idx)

	var filtered := _get_filtered_h_recollections()
	var total_pages := maxi(1, int(ceil(float(filtered.size()) / float(HREC_PER_PAGE))))
	_hrec_page = clampi(_hrec_page, 0, total_pages - 1)
	var hero_name := _hrec_hero_groups[_hrec_hero_idx]
	_hrec_page_label.text = "H 回想 · %s — 第 %d / %d 页（本组 %d 段，#540 独立沙箱）" % [
		hero_name, _hrec_page + 1, total_pages, filtered.size()
	]

	var start := _hrec_page * HREC_PER_PAGE
	for i in range(HREC_PER_PAGE):
		var c: Dictionary = _hrec_cards[i]
		var panel: Panel = c["panel"]
		var tr: TextureRect = c["tex"]
		var lock_lbl: Label = c["lock"]
		var cap: Label = c["cap"]
		tr.texture = null

		var hidx := start + i
		if hidx < filtered.size():
			var hc: Dictionary = filtered[hidx]
			var unlocked := bool(hc.get("unlocked", false))
			c["script_name"] = str(hc.get("script_name", ""))
			c["kaisou_id"] = int(hc.get("kaisou_id", 100))
			c["unlocked"] = unlocked
			panel.visible = true
			if unlocked:
				var hg3_asset := str(hc.get("btn_hg3_asset", ""))
				var tn := _load_ui_tex(hg3_asset, int(hc.get("btn_entry_normal", 0)))
				tr.texture = tn
				lock_lbl.visible = (tn == null)
				lock_lbl.text = str(c["script_name"]) if tn == null else ""
				cap.text = str(hc.get("title", c["script_name"]))
			else:
				lock_lbl.visible = true
				lock_lbl.text = "🔒 未解锁"
				cap.text = "未解锁 H 回想"
		else:
			panel.visible = false
			c["unlocked"] = false


func _refresh_sysvoice_page() -> void:
	if _sysvoice_gallery.is_empty():
		for sc in _sv_char_slots:
			(sc["btn"] as Button).visible = false
		for eb in _sv_event_btns:
			(eb["btn"] as Button).visible = false
		return

	_sysvoice_char_idx = clampi(_sysvoice_char_idx, 0, _sysvoice_gallery.size() - 1)
	for i in range(SYSVOICE_CHAR_POOL_SIZE):
		var sc: Dictionary = _sv_char_slots[i]
		var cbtn: Button = sc["btn"]
		var vis: TextureRect = sc["visual"]
		if i < _sysvoice_gallery.size() and _sysvoice_gallery[i] is Dictionary:
			var cd: Dictionary = _sysvoice_gallery[i]
			var selected := (i == _sysvoice_char_idx)
			cbtn.visible = true
			cbtn.text = "      " + str(cd.get("display_name", "角色%d" % (i + 1)))
			_style_btn(cbtn, selected)
			var hg3 := str(cd.get("btn_hg3_asset", "sys_secret"))
			var tn := _load_ui_tex(hg3, int(cd.get("btn_entry_normal", 200 + i)))
			var th := _load_ui_tex(hg3, int(cd.get("btn_entry_hover", 230 + i)))
			sc["tex_n"] = tn
			sc["tex_h"] = th if th != null else tn
			sc["has_tex"] = (tn != null)
			if bool(sc["has_tex"]):
				vis.texture = sc["tex_h"] if selected else sc["tex_n"]
				vis.visible = true
			else:
				vis.texture = null
				vis.visible = false
		else:
			cbtn.visible = false

	var active_cd: Dictionary = _sysvoice_gallery[_sysvoice_char_idx]
	var char_name := str(active_cd.get("display_name", ""))
	var events: Array = active_cd.get("events", [])
	for ei in range(SYSVOICE_EVENT_POOL_SIZE):
		var slot: Dictionary = _sv_event_btns[ei]
		var ebtn: Button = slot["btn"]
		if ei < events.size() and events[ei] is Dictionary:
			var ev: Dictionary = events[ei]
			var eid := str(ev.get("event_id", ""))
			var aname := str(ev.get("asset_name", ""))
			var lbl := str(SYSVOICE_EVENT_LABELS.get(eid, "%02d. %s" % [ei + 1, eid]))
			slot["event_id"] = eid
			slot["asset_name"] = aname
			slot["label"] = lbl
			ebtn.text = "  ▶ %s\n      %s" % [lbl, aname]
			ebtn.visible = true
		else:
			ebtn.visible = false

	if _sv_now_label != null:
		_sv_now_label.text = "系统语音鉴赏 · 当前角色：%s（共 %d 项事件，点击试听；已移除 PC 导出 WAV）" % [
			char_name, events.size()
		]


func _on_cg_group_tab_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if _has_cg_tabs and idx >= 0 and idx < _cg_tabs_meta.size():
			_cg_tab_idx = idx
			_cg_page = 0
			_refresh_cg_page()


func _on_sysvoice_char_select_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if idx >= 0 and idx < _sysvoice_gallery.size():
			_sysvoice_char_idx = idx
			_refresh_sysvoice_page()


func _on_sysvoice_event_gui_input(event: InputEvent, ei: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if ei >= 0 and ei < _sv_event_btns.size():
			var slot: Dictionary = _sv_event_btns[ei]
			var aname := str(slot["asset_name"])
			if not aname.is_empty() and _audio_mgr != null and _audio_mgr.has_method("play_sysvoice_asset"):
				var ok := bool(_audio_mgr.call("play_sysvoice_asset", aname))
				if ok:
					_sysvoice_played_count += 1
				var char_name := str((_sysvoice_gallery[_sysvoice_char_idx] as Dictionary).get("display_name", "")) if _sysvoice_char_idx < _sysvoice_gallery.size() else ""
				if _sv_now_label != null:
					_sv_now_label.text = "正在试听：%s · %s (%s)%s" % [char_name, str(slot["label"]), aname, "" if ok else " [音频未命中]"]


func _on_sysvoice_stop_gui_input(event: InputEvent) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if _audio_mgr != null and _audio_mgr.has_method("stop_sysvoice"):
			_audio_mgr.call("stop_sysvoice")
		_refresh_sysvoice_page()


func _on_tab_gui_input(event: InputEvent, tid: String) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		switch_tab(tid)


func _on_close_gui_input(event: InputEvent) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		close_requested.emit()


func _on_cg_page_step(event: InputEvent, delta_p: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		var bounds := _get_active_cg_slice_bounds()
		var total_pages := maxi(1, int(ceil(float(int(bounds["count"])) / float(CG_PER_PAGE))))
		_cg_page = posmod(_cg_page + delta_p, total_pages)
		_refresh_cg_page()


func _on_cg_card_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if idx >= 0 and idx < _cg_cards.size():
			var gidx := int(_cg_cards[idx]["group_idx"])
			if gidx >= 0 and bool(_cg_cards[idx]["unlocked"]):
				open_cg_group_fullscreen(gidx)


func _on_cg_full_gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.pressed:
			get_viewport().set_input_as_handled()
			if mb.button_index == MOUSE_BUTTON_RIGHT:
				_close_cg_fullscreen(true)
			elif mb.button_index == MOUSE_BUTTON_LEFT:
				advance_cg_fullscreen_variant()
	elif event is InputEventScreenTouch:
		if (event as InputEventScreenTouch).pressed:
			get_viewport().set_input_as_handled()
			advance_cg_fullscreen_variant()


func _on_cg_full_close_gui_input(event: InputEvent) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		_close_cg_fullscreen(true)


func _on_bgm_page_step(event: InputEvent, delta_p: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		var tracks: Array = _catalog.get("bgm_tracks", [])
		var total_pages := maxi(1, int(ceil(float(tracks.size()) / float(BGM_PER_PAGE))))
		_bgm_page = posmod(_bgm_page + delta_p, total_pages)
		_refresh_bgm_page()


func _on_bgm_row_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if idx >= 0 and idx < _bgm_rows.size() and bool(_bgm_rows[idx]["unlocked"]):
			play_bgm_track(str(_bgm_rows[idx]["asset"]))


func play_bgm_track(asset_name: String) -> bool:
	if _audio_mgr == null:
		return false
	var ok := bool(_audio_mgr.call("play_extra_bgm", asset_name))
	_refresh_bgm_page()
	return ok


func _on_bgm_stop_gui_input(event: InputEvent) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if _audio_mgr != null:
			_audio_mgr.call("stop_extra_bgm")
		_refresh_bgm_page()


func _on_movie_card_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if idx >= 0 and idx < _movie_cards.size() and bool(_movie_cards[idx]["unlocked"]):
			play_extra_movie_requested.emit(str(_movie_cards[idx]["asset"]))


func _on_rec_hero_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		_rec_hero_idx = clampi(idx, 0, maxi(_rec_hero_groups.size() - 1, 0))
		_rec_page = 0
		_refresh_recollection_page()


func _on_rec_page_step(event: InputEvent, delta_p: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		var filtered := _get_filtered_recollections()
		var total_pages := maxi(1, int(ceil(float(filtered.size()) / float(REC_PER_PAGE))))
		_rec_page = posmod(_rec_page + delta_p, total_pages)
		_refresh_recollection_page()


func _on_rec_card_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if idx >= 0 and idx < _rec_cards.size() and bool(_rec_cards[idx]["unlocked"]):
			start_recollection_requested.emit(str(_rec_cards[idx]["script_name"]), int(_rec_cards[idx]["kaisou_id"]))


func _on_hrec_hero_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		_hrec_hero_idx = clampi(idx, 0, maxi(_hrec_hero_groups.size() - 1, 0))
		_hrec_page = 0
		_refresh_hscene_page()


func _on_hrec_page_step(event: InputEvent, delta_p: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		var filtered := _get_filtered_h_recollections()
		var total_pages := maxi(1, int(ceil(float(filtered.size()) / float(HREC_PER_PAGE))))
		_hrec_page = posmod(_hrec_page + delta_p, total_pages)
		_refresh_hscene_page()


func _on_hrec_card_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if idx >= 0 and idx < _hrec_cards.size() and bool(_hrec_cards[idx]["unlocked"]):
			start_recollection_requested.emit(str(_hrec_cards[idx]["script_name"]), int(_hrec_cards[idx]["kaisou_id"]))


func is_cg_fullscreen_active() -> bool:
	return _cg_full_active


func close_cg_fullscreen() -> void:
	_close_cg_fullscreen(true)


func get_tab_global_rect(tab_id: String) -> Rect2:
	if _tab_buttons.has(tab_id) and (_tab_buttons[tab_id] as Control).visible:
		return (_tab_buttons[tab_id] as Control).get_global_rect()
	return Rect2()


func get_cg_group_tab_global_rect(idx: int) -> Rect2:
	if _has_cg_tabs and idx >= 0 and idx < _cg_tab_btns.size() and _cg_tab_btns[idx].visible:
		return _cg_tab_btns[idx].get_global_rect()
	return Rect2()


func get_sysvoice_char_global_rect(idx: int) -> Rect2:
	if idx >= 0 and idx < _sv_char_slots.size() and (_sv_char_slots[idx]["btn"] as Control).visible:
		return (_sv_char_slots[idx]["btn"] as Control).get_global_rect()
	return Rect2()


func get_sysvoice_event_global_rect(ei: int) -> Rect2:
	if ei >= 0 and ei < _sv_event_btns.size() and (_sv_event_btns[ei]["btn"] as Control).visible:
		return (_sv_event_btns[ei]["btn"] as Control).get_global_rect()
	return Rect2()


func get_movie_card_global_rect(idx: int) -> Rect2:
	if idx >= 0 and idx < _movie_cards.size() and (_movie_cards[idx]["btn"] as Control).visible:
		return (_movie_cards[idx]["btn"] as Control).get_global_rect()
	return Rect2()


func get_debug_stats() -> Dictionary:
	var live_thumbs := 0
	for c in _cg_cards:
		if (c["tex"] as TextureRect).texture != null:
			live_thumbs += 1
	var bgm_tex_cnt := 0
	for r in _bgm_rows:
		if bool(r["has_tex"]):
			bgm_tex_cnt += 1
	var rec_tex_cnt := 0
	for rc in _rec_cards:
		if bool(rc["has_tex"]):
			rec_tex_cnt += 1
	var hrec_tex_cnt := 0
	for hc in _hrec_cards:
		if (hc["tex"] as TextureRect).texture != null:
			hrec_tex_cnt += 1
	var movie_tex_cnt := 0
	for mc in _movie_cards:
		if bool(mc["has_tex"]):
			movie_tex_cnt += 1
	return {
		"visible": visible,
		"is_720p_layout": _is_720p_layout,
		"has_hscene_tab": _has_hscene_tab,
		"has_cg_tabs": _has_cg_tabs,
		"has_sysvoice_gallery": _has_sysvoice_gallery,
		"cg_tab_count": _cg_tabs_meta.size(),
		"cg_tab_idx": _cg_tab_idx,
		"sysvoice_char_count": _sysvoice_gallery.size(),
		"sysvoice_char_idx": _sysvoice_char_idx,
		"sysvoice_played_count": _sysvoice_played_count,
		"active_tab": _active_tab,
		"cg_page": _cg_page,
		"bgm_page": _bgm_page,
		"rec_hero_idx": _rec_hero_idx,
		"rec_page": _rec_page,
		"rec_hero_count": _rec_hero_groups.size(),
		"hrec_hero_idx": _hrec_hero_idx,
		"hrec_hero_count": _hrec_hero_groups.size(),
		"cg_pool_size": _cg_cards.size(),
		"live_cg_thumbs": live_thumbs,
		"bgm_textured_buttons": bgm_tex_cnt,
		"rec_textured_buttons": rec_tex_cnt,
		"hrec_textured_cards": hrec_tex_cnt,
		"movie_textured_buttons": movie_tex_cnt,
		"cg_full_active": _cg_full_active,
		"cg_full_tex_alive": _cg_full_tex != null and _cg_full_tex.texture != null,
		"cg_viewed_count": _cg_viewed_count,
		"runtime_add_child_count": _runtime_add_child_count,
	}


func _exit_tree() -> void:
	release_all_page_textures()
