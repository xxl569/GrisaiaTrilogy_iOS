extends Control
class_name MetaExtraPanel
## Extra 四大鉴赏面板（运行期严格 0 add_child）：
## 1. CG 鉴赏（cglist.dat 165 组 / 568 差分）：固定 4×3 = 12 格缩略图池，Rust CPU 侧缩至 208×117 后传入，翻页替换、关窗置空；
##    点进全屏浏览复用单张全屏 TextureRect，切下张前立刻置空旧大纹理（超大 CG 不入 LRU），退回列表触发 purge_unused_textures()；
## 2. BGM 鉴赏（41 曲）：固定 12 行分页列表，单播放器切歌即丢旧 AudioStreamOggVorbis；
## 3. 影片鉴赏（13 条 .ogv）：固定 14 槽网格，100% 复用 ChoiceAndMovieLayer（purge -> play -> stream = null）；
## 4. 场景回想（16 段 #900 沙箱）：按 5 位女主分页，记住当前页签/页码，退出回想精准恢复原页码与 Extra BGM。

signal close_requested
signal play_extra_movie_requested(movie_name: String)
signal start_recollection_requested(script_name: String, kaisou_id: int)

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const CG_PER_PAGE := 12
const BGM_PER_PAGE := 12
const MOVIE_POOL_SIZE := 14
const REC_POOL_SIZE := 8
const HERO_GROUPS := ["由美子", "天音", "满", "莳菜", "幸"]

var _runtime: Node = null
var _audio_mgr: Node = null
var _font: Font = null

var _catalog: Dictionary = {}
var _active_tab: String = "cg" # "cg" | "bgm" | "movie" | "recollection"
var _cg_page: int = 0
var _bgm_page: int = 0
var _rec_hero_idx: int = 0

var _tab_buttons: Dictionary = {}
var _pages: Dictionary = {}
var _status_label: Label = null

# CG 12 格缩略图池与全屏浏览单图
var _cg_cards: Array[Dictionary] = []
var _cg_page_label: Label = null
var _cg_full_overlay: ColorRect = null
var _cg_full_tex: TextureRect = null
var _cg_full_caption: Label = null
var _cg_full_active: bool = false
var _cg_full_variants: PackedStringArray = PackedStringArray()
var _cg_full_variant_idx: int = 0
var _cg_full_group_base: String = ""
var _cg_viewed_count: int = 0

# BGM 41 曲固定 12 行池
var _bgm_rows: Array[Dictionary] = []
var _bgm_page_label: Label = null
var _bgm_now_label: Label = null

# 影片 13 条固定网格池
var _movie_cards: Array[Dictionary] = []

# 场景回想固定池
var _rec_hero_btns: Array[Button] = []
var _rec_cards: Array[Dictionary] = []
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


func _build_ui() -> void:
	var bg := ColorRect.new()
	bg.color = Color(0.04, 0.05, 0.09, 0.95)
	bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(bg)
	bg.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	# 顶栏：4 大鉴赏页签 + 返回标题
	var top := ColorRect.new()
	top.position = Vector2(0.0, 0.0)
	top.size = Vector2(1024.0, 48.0)
	top.color = Color(0.08, 0.11, 0.18, 0.98)
	top.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(top)

	var title := _make_label("EXTRA / 鉴赏模式", 20, Color(1.0, 0.94, 0.76, 1.0))
	title.position = Vector2(18.0, 10.0)
	title.size = Vector2(210.0, 28.0)
	top.add_child(title)

	var tabs_box := HBoxContainer.new()
	tabs_box.position = Vector2(236.0, 8.0)
	tabs_box.size = Vector2(600.0, 32.0)
	tabs_box.add_theme_constant_override("separation", 8)
	tabs_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	top.add_child(tabs_box)

	var tab_defs := [
		{"id": "cg", "label": "CG 鉴赏"},
		{"id": "bgm", "label": "BGM 鉴赏"},
		{"id": "movie", "label": "影片鉴赏"},
		{"id": "recollection", "label": "场景回想"},
	]
	for td in tab_defs:
		var tid: String = str(td["id"])
		var tb := _make_btn("ExtraTab_%s" % tid, str(td["label"]), 15)
		tb.custom_minimum_size = Vector2(132.0, 32.0)
		tb.gui_input.connect(_on_tab_gui_input.bind(tid))
		tabs_box.add_child(tb)
		_tab_buttons[tid] = tb

	var back_btn := _make_btn("ExtraCloseBtn", "返回标题", 15)
	back_btn.position = Vector2(884.0, 8.0)
	back_btn.size = Vector2(122.0, 32.0)
	back_btn.gui_input.connect(_on_close_gui_input)
	top.add_child(back_btn)

	# 中部内容区
	var body := Control.new()
	body.position = Vector2(0.0, 48.0)
	body.size = Vector2(1024.0, 488.0)
	body.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(body)

	_build_cg_page(body)
	_build_bgm_page(body)
	_build_movie_page(body)
	_build_recollection_page(body)

	# 底状态栏
	var bot := ColorRect.new()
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

	var full_close := _make_btn("CgFullCloseBtn", "返回列表", 14)
	full_close.position = Vector2(896.0, 534.0)
	full_close.size = Vector2(112.0, 32.0)
	full_close.gui_input.connect(_on_cg_full_close_gui_input)
	_cg_full_overlay.add_child(full_close)


func _build_cg_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_cg"
	page.size = parent.size
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["cg"] = page

	# 顶部翻页条
	var prev_btn := _make_btn("CgPrevPageBtn", "◀ 上一页", 14)
	prev_btn.position = Vector2(24.0, 10.0)
	prev_btn.size = Vector2(116.0, 32.0)
	prev_btn.gui_input.connect(_on_cg_page_step.bind(-1))
	page.add_child(prev_btn)

	_cg_page_label = _make_label("CG 第 1 / 14 页", 15, Color(1.0, 0.94, 0.78, 1.0))
	_cg_page_label.position = Vector2(156.0, 14.0)
	_cg_page_label.size = Vector2(712.0, 24.0)
	_cg_page_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	page.add_child(_cg_page_label)

	var next_btn := _make_btn("CgNextPageBtn", "下一页 ▶", 14)
	next_btn.position = Vector2(884.0, 10.0)
	next_btn.size = Vector2(116.0, 32.0)
	next_btn.gui_input.connect(_on_cg_page_step.bind(1))
	page.add_child(next_btn)

	# 固定 4×3 = 12 格缩略图池（每格 228×134，缩略图 208×117）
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

	var prev_btn := _make_btn("BgmPrevPageBtn", "◀ 上一页", 14)
	prev_btn.position = Vector2(24.0, 12.0)
	prev_btn.size = Vector2(110.0, 32.0)
	prev_btn.gui_input.connect(_on_bgm_page_step.bind(-1))
	page.add_child(prev_btn)

	_bgm_page_label = _make_label("BGM 第 1 / 4 页（共 41 曲）", 15, Color(1.0, 0.94, 0.78, 1.0))
	_bgm_page_label.position = Vector2(144.0, 16.0)
	_bgm_page_label.size = Vector2(260.0, 24.0)
	page.add_child(_bgm_page_label)

	_bgm_now_label = _make_label("正在播放：--", 15, Color(0.68, 0.92, 1.0, 1.0))
	_bgm_now_label.position = Vector2(414.0, 16.0)
	_bgm_now_label.size = Vector2(334.0, 24.0)
	page.add_child(_bgm_now_label)

	var stop_btn := _make_btn("BgmStopBtn", "■ 停止播放", 14)
	stop_btn.position = Vector2(758.0, 12.0)
	stop_btn.size = Vector2(114.0, 32.0)
	stop_btn.gui_input.connect(_on_bgm_stop_gui_input)
	page.add_child(stop_btn)

	var next_btn := _make_btn("BgmNextPageBtn", "下一页 ▶", 14)
	next_btn.position = Vector2(884.0, 12.0)
	next_btn.size = Vector2(116.0, 32.0)
	next_btn.gui_input.connect(_on_bgm_page_step.bind(1))
	page.add_child(next_btn)

	# 固定 2×6 = 12 曲槽位复用
	for i in range(BGM_PER_PAGE):
		var col := int(i / 6)
		var row := i % 6
		var btn := _make_btn("BgmTrackBtn_%d" % i, "", 15)
		btn.position = Vector2(28.0 + float(col) * 492.0, 60.0 + float(row) * 68.0)
		btn.size = Vector2(476.0, 56.0)
		btn.alignment = HORIZONTAL_ALIGNMENT_LEFT
		btn.gui_input.connect(_on_bgm_row_gui_input.bind(i))
		page.add_child(btn)
		_bgm_rows.append({"btn": btn, "asset": "", "title": "", "unlocked": false})


func _build_movie_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_movie"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["movie"] = page

	var h := _make_label("影片鉴赏（13 条 .ogv，起播前强制清理未引用纹理，播完即刻释放解码器）", 15, Color(1.0, 0.94, 0.78, 1.0))
	h.position = Vector2(28.0, 14.0)
	h.size = Vector2(968.0, 26.0)
	page.add_child(h)

	for i in range(MOVIE_POOL_SIZE):
		var col := i % 3
		var row := int(i / 3)
		var btn := _make_btn("ExtraMovieBtn_%d" % i, "", 15)
		btn.position = Vector2(28.0 + float(col) * 328.0, 52.0 + float(row) * 84.0)
		btn.size = Vector2(312.0, 70.0)
		btn.visible = false
		btn.gui_input.connect(_on_movie_card_gui_input.bind(i))
		page.add_child(btn)
		_movie_cards.append({"btn": btn, "asset": "", "unlocked": false, "has_ogv": false})


func _build_recollection_page(parent: Control) -> void:
	var page := Control.new()
	page.name = "ExtraPage_recollection"
	page.size = parent.size
	page.visible = false
	page.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(page)
	_pages["recollection"] = page

	var h := _make_label("场景回想（#900 独立沙箱：双层硬锁存读档，播完或点菜单「返回鉴赏」原子清理回本页）", 14, Color(1.0, 0.92, 0.72, 1.0))
	h.position = Vector2(28.0, 12.0)
	h.size = Vector2(968.0, 24.0)
	page.add_child(h)

	# 5 位女主角分页按钮
	var hbox := HBoxContainer.new()
	hbox.position = Vector2(28.0, 46.0)
	hbox.size = Vector2(968.0, 36.0)
	hbox.add_theme_constant_override("separation", 10)
	hbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
	page.add_child(hbox)

	for i in range(HERO_GROUPS.size()):
		var hb := _make_btn("RecHeroBtn_%d" % i, HERO_GROUPS[i], 15)
		hb.custom_minimum_size = Vector2(146.0, 34.0)
		hb.gui_input.connect(_on_rec_hero_gui_input.bind(i))
		hbox.add_child(hb)
		_rec_hero_btns.append(hb)

	for i in range(REC_POOL_SIZE):
		var col := i % 2
		var row := int(i / 2)
		var btn := _make_btn("RecSceneBtn_%d" % i, "", 16)
		btn.position = Vector2(28.0 + float(col) * 492.0, 100.0 + float(row) * 90.0)
		btn.size = Vector2(476.0, 76.0)
		btn.visible = false
		btn.gui_input.connect(_on_rec_card_gui_input.bind(i))
		page.add_child(btn)
		_rec_cards.append({"btn": btn, "script_name": "", "kaisou_id": 11, "unlocked": false})


func setup(runtime_node: Node, audio_mgr: Node) -> void:
	_runtime = runtime_node
	_audio_mgr = audio_mgr


func open_panel(initial_tab: String = "", preserve_state: bool = false) -> void:
	if _runtime == null:
		return
	_catalog = _runtime.call("get_extra_catalog")
	if not preserve_state:
		_cg_page = 0
		_bgm_page = 0
		_rec_hero_idx = 0
		_active_tab = initial_tab if not initial_tab.is_empty() else "cg"
	elif not initial_tab.is_empty():
		_active_tab = initial_tab

	visible = true
	_cg_full_overlay.visible = false
	_cg_full_active = false
	_cg_full_tex.texture = null
	_update_status_bar()
	switch_tab(_active_tab)


func close_panel() -> void:
	visible = false
	_close_cg_fullscreen(false)
	release_all_cg_textures()
	if _runtime != null and _runtime.has_method("purge_unused_textures"):
		_runtime.call("purge_unused_textures")


func release_all_cg_textures() -> void:
	for c in _cg_cards:
		(c["tex"] as TextureRect).texture = null
	if _cg_full_tex != null:
		_cg_full_tex.texture = null


func switch_tab(tab_id: String) -> void:
	if not _pages.has(tab_id):
		tab_id = "cg"
	# 离开 CG 页立刻清空 12 格缩略图纹理释放显存
	if _active_tab == "cg" and tab_id != "cg":
		release_all_cg_textures()
	_active_tab = tab_id
	for tid in _pages.keys():
		(_pages[tid] as Control).visible = (tid == tab_id)
	for tid in _tab_buttons.keys():
		_style_btn(_tab_buttons[tid], tid == tab_id)
	match tab_id:
		"cg":
			_refresh_cg_page()
		"bgm":
			_refresh_bgm_page()
		"movie":
			_refresh_movie_page()
		"recollection":
			_refresh_recollection_page()


func _update_status_bar() -> void:
	var cg_groups: Array = _catalog.get("cg_groups", [])
	var cg_vars := int(_catalog.get("cg_total_variants", 0))
	var bgms: Array = _catalog.get("bgm_tracks", [])
	var movies: Array = _catalog.get("movies", [])
	var recs: Array = _catalog.get("recollections", [])
	var preview := bool(_catalog.get("preview_unlock_all", false))
	var mode_tag := "【鉴赏全解锁预览已开启（不修改真实进度）】" if preview else "【真实进度模式】"
	_status_label.text = "%s  CG: %d组/%d差分 | BGM: %d曲 | 影片: %d条 | 回想: %d段" % [
		mode_tag, cg_groups.size(), cg_vars, bgms.size(), movies.size(), recs.size()
	]


func _refresh_cg_page() -> void:
	release_all_cg_textures()
	var groups: Array = _catalog.get("cg_groups", [])
	var total_pages := maxi(1, int(ceil(float(groups.size()) / float(CG_PER_PAGE))))
	_cg_page = clampi(_cg_page, 0, total_pages - 1)
	_cg_page_label.text = "CG 鉴赏 第 %d / %d 页（共 %d 组 / %d 差分）" % [
		_cg_page + 1, total_pages, groups.size(), int(_catalog.get("cg_total_variants", 0))
	]

	var start := _cg_page * CG_PER_PAGE
	for i in range(CG_PER_PAGE):
		var c: Dictionary = _cg_cards[i]
		var gidx := start + i
		var panel: Panel = c["panel"]
		var tr: TextureRect = c["tex"]
		var lock: Label = c["lock"]
		var cap: Label = c["cap"]
		if gidx < groups.size() and groups[gidx] is Dictionary:
			var g: Dictionary = groups[gidx]
			var unlocked := bool(g.get("unlocked", false))
			var base_name := str(g.get("base_name", ""))
			var vars: PackedStringArray = g.get("variants", PackedStringArray())
			panel.visible = true
			c["group_idx"] = gidx
			c["unlocked"] = unlocked
			cap.text = "#%03d %s (%d差分)" % [gidx + 1, base_name, vars.size()]
			if unlocked and _runtime != null:
				# Rust CPU 侧当场缩至 <=208×117 并释放原尺寸 RGBA，绝不入 LRU
				var tex: Texture2D = _runtime.call("load_cg_thumbnail_texture", base_name, 208, 117)
				if tex == null and vars.size() > 0:
					tex = _runtime.call("load_cg_thumbnail_texture", str(vars[0]), 208, 117)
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
	# 切下张前先释放旧大纹理，绝不双份大 CG 驻留显存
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
		var tidx := start + i
		if tidx < tracks.size() and tracks[tidx] is Dictionary:
			var tr: Dictionary = tracks[tidx]
			var asset := str(tr.get("asset_name", ""))
			var title := str(tr.get("title", asset))
			var unlocked := bool(tr.get("unlocked", false))
			r["asset"] = asset
			r["title"] = title
			r["unlocked"] = unlocked
			btn.visible = true
			btn.disabled = not unlocked
			var playing := (asset == cur_bgm)
			btn.text = ("  ♪ %s" % title) if unlocked else ("  🔒 ??? (%s)" % asset)
			_style_btn(btn, playing)
		else:
			btn.visible = false


func _refresh_movie_page() -> void:
	var movies: Array = _catalog.get("movies", [])
	for i in range(MOVIE_POOL_SIZE):
		var c: Dictionary = _movie_cards[i]
		var btn: Button = c["btn"]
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
			if unlocked:
				btn.text = "%02d. %s\n[%s]" % [i + 1, title, "可播放 .ogv" if has_ogv else "缺少 .ogv"]
			else:
				btn.text = "%02d. ???（未解锁）" % (i + 1)
		else:
			btn.visible = false


func _refresh_recollection_page() -> void:
	for i in range(_rec_hero_btns.size()):
		_style_btn(_rec_hero_btns[i], i == _rec_hero_idx)

	var target_hero: String = str(HERO_GROUPS[clampi(_rec_hero_idx, 0, HERO_GROUPS.size() - 1)])
	var all_recs: Array = _catalog.get("recollections", [])
	var filtered: Array = []
	for rc in all_recs:
		if rc is Dictionary and str(rc.get("hero_group", "")) == target_hero:
			filtered.append(rc)

	for i in range(REC_POOL_SIZE):
		var c: Dictionary = _rec_cards[i]
		var btn: Button = c["btn"]
		if i < filtered.size():
			var rc: Dictionary = filtered[i]
			var unlocked := bool(rc.get("unlocked", false))
			c["script_name"] = str(rc.get("script_name", ""))
			c["kaisou_id"] = int(rc.get("kaisou_id", 11))
			c["unlocked"] = unlocked
			btn.visible = true
			btn.disabled = not unlocked
			btn.text = ("%s\n脚本: %s  (#900=%d)" % [str(rc.get("title", "")), str(c["script_name"]), int(c["kaisou_id"])]) if unlocked else "🔒 未解锁回想"
		else:
			btn.visible = false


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
		var groups: Array = _catalog.get("cg_groups", [])
		var total_pages := maxi(1, int(ceil(float(groups.size()) / float(CG_PER_PAGE))))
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
		_rec_hero_idx = clampi(idx, 0, HERO_GROUPS.size() - 1)
		_refresh_recollection_page()


func _on_rec_card_gui_input(event: InputEvent, idx: int) -> void:
	if _is_left_or_touch_press(event):
		get_viewport().set_input_as_handled()
		if idx >= 0 and idx < _rec_cards.size() and bool(_rec_cards[idx]["unlocked"]):
			start_recollection_requested.emit(str(_rec_cards[idx]["script_name"]), int(_rec_cards[idx]["kaisou_id"]))


func is_cg_fullscreen_active() -> bool:
	return _cg_full_active


func close_cg_fullscreen() -> void:
	_close_cg_fullscreen(true)


func get_debug_stats() -> Dictionary:
	var live_thumbs := 0
	for c in _cg_cards:
		if (c["tex"] as TextureRect).texture != null:
			live_thumbs += 1
	return {
		"visible": visible,
		"active_tab": _active_tab,
		"cg_page": _cg_page,
		"bgm_page": _bgm_page,
		"rec_hero_idx": _rec_hero_idx,
		"cg_pool_size": _cg_cards.size(),
		"live_cg_thumbs": live_thumbs,
		"cg_full_active": _cg_full_active,
		"cg_full_tex_alive": _cg_full_tex != null and _cg_full_tex.texture != null,
		"cg_viewed_count": _cg_viewed_count,
		"runtime_add_child_count": _runtime_add_child_count,
	}


func _exit_tree() -> void:
	release_all_cg_textures()
