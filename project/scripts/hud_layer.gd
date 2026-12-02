extends CanvasLayer
class_name HudLayer
## 第二层常驻表现层（CanvasLayer 10）：
## 1. 最底全屏透明 ClickCatcher（mouse_filter = STOP，仅消费 _gui_input，禁止 _unhandled_input）：
##    - 双指触控隐藏/恢复 UI（全部手指抬起前禁止翻页）；
##    - 单指上滑 > 80px 发出 open_log_requested；
##    - Skip/Auto 激活态下单指轻点仅停止 Skip/Auto 不顺手翻页；
## 2. 底部花纹对话框（实时从 VFS 加载 sys_mwnd.hg3）+ NVL 全屏小说模式追加/清页；
## 3. RichTextLabel 富文本 + 轻量对象池 Ruby 注音 Label（跟随 visible_characters 显隐，支持自动换行定位）；
## 4. 打字机二段点击铁律（未播完仅拉满绝不触发 advance_requested，播完再点才推进 VM）；
## 5. 右下角竖排 6 键（Skip / Auto / Next / Prev / Q.Save / Q.Load）全部 STOP 绝不穿透。

signal advance_requested
signal stop_skip_auto_requested
signal open_log_requested
signal open_menu_requested
signal quick_action_requested(action_id: String)

const FONT_PATH := "res://assets/fonts/WenQuanYiMicroHei-CN.ttf"
const FW_MASK_SHADER_PATH := "res://shaders/fw_alpha_mask.gdshader"
const RUBY_POOL_SIZE := 24
const FW_SLOT_COUNT := 4
const BASE_ADV_FONT_SIZE := 19
const BASE_NVL_FONT_SIZE := 22
const RUBY_FONT_SIZE := 10
const ADV_LINE_SEPARATION := 10
const NVL_LINE_SEPARATION := 12
const SWIPE_UP_THRESHOLD := 80.0

# 右下角 6 键（严格对齐 UPDATE01.INT/sys_mwnd.hg3 三态 100..105 / 200..205 / 300..305，
# 热区向右贴边至 x=1024、向下贴边至 y=576，相邻按键 0px 死区缝隙，顶边 y=432 绝不冲出对话框顶边 422）
const QUICK_BTN_SPECS := [
	{"id": "skip",  "entry_n": 100, "entry_h": 200, "entry_p": 300, "rect": Rect2(934.0, 110.0, 90.0, 24.0)},
	{"id": "auto",  "entry_n": 101, "entry_h": 201, "entry_p": 301, "rect": Rect2(934.0, 134.0, 90.0, 23.0)},
	{"id": "next",  "entry_n": 102, "entry_h": 202, "entry_p": 302, "rect": Rect2(934.0, 157.0, 90.0, 23.0)},
	{"id": "prev",  "entry_n": 103, "entry_h": 203, "entry_p": 303, "rect": Rect2(934.0, 180.0, 90.0, 23.0)},
	{"id": "qsave", "entry_n": 104, "entry_h": 204, "entry_p": 304, "rect": Rect2(934.0, 203.0, 90.0, 23.0)},
	{"id": "qload", "entry_n": 105, "entry_h": 205, "entry_p": 305, "rect": Rect2(934.0, 226.0, 90.0, 28.0)},
]

# 独立 576p / 720p 对话框排版配置（纯由 GameProfile / sys_mwnd 画布宽度驱动，严禁在 576p 路径硬塞分支破坏 G1/G2）
const LAYOUT_PRESET_576P := {
	"adv_font_size": BASE_ADV_FONT_SIZE,
	"nvl_font_size": BASE_NVL_FONT_SIZE,
	"speaker_font_size": 20,
	"ruby_font_size": RUBY_FONT_SIZE,
	"adv_line_sep": ADV_LINE_SEPARATION,
	"nvl_line_sep": NVL_LINE_SEPARATION,
	"str_right_pad": 22.0,
	"extra_btn_size": Vector2(54.0, 26.0),
	"extra_btn_font": 15,
	"badge_font": 14,
	"badge_width": 122.0,
}
const LAYOUT_PRESET_720P := {
	"adv_font_size": 24,
	"nvl_font_size": 26,
	"speaker_font_size": 24,
	"ruby_font_size": 12,
	"adv_line_sep": 12,
	"nvl_line_sep": 14,
	"str_right_pad": 26.0,
	"extra_btn_size": Vector2(66.0, 30.0),
	"extra_btn_font": 17,
	"badge_font": 16,
	"badge_width": 146.0,
}

# 对话框右上檐原厂功能图标（语音重播 107/207 @(863,432) 与隐藏窗口 106/206 @(899,433)）
const QUICK_ICON_SPECS := [
	{"id": "voice", "entry_n": 107, "entry_h": 207, "entry_p": 107, "rect": Rect2(858.0, 106.0, 36.0, 34.0)},
	{"id": "hide",  "entry_n": 106, "entry_h": 206, "entry_p": 106, "rect": Rect2(894.0, 106.0, 36.0, 34.0)},
]
# 720p 9 键对话框专属第 9 键（108/208/308 `_SYS_SAVE` 快捷存档，仅当 sys_mwnd.hg3 含 entry 108 时显示）
const QUICK_SAVE_ICON_SPEC := {
	"id": "save", "entry_n": 108, "entry_h": 208, "entry_p": 308, "rect": Rect2(1070.0, 122.0, 48.0, 36.0),
}

var _runtime: Node = null
var _font: Font = null
var _logical_size := Vector2(1024.0, 576.0)
var _safe_insets := Vector4.ZERO # (left, top, right, bottom)
var _use_debug_safe_insets: bool = false

# 跨部参数化 HUD / Fw 布局度量（默认 G1 1024x576，setup 时由 Cs2Runtime.get_hud_layout_metrics 动态覆盖）
var _mwnd_canvas_size := Vector2(1024.0, 254.0)
var _mwnd_py: float = 322.0
var _fw_y_bias: float = -160.0
var _fbase_pos := Vector2(96.0, 1.0)
var _fpl_rect := Rect2(0.0, 3.0, 231.0, 251.0)
var _str_rect := Rect2(246.0, 142.0, 648.0, 102.0)
var _name_rect := Rect2(238.0, 116.0, 312.0, 27.0)
var _click_rect := Rect2(877.0, 208.0, 37.0, 37.0)
var _is_720p_layout: bool = false
var _active_adv_font_size: int = BASE_ADV_FONT_SIZE
var _active_nvl_font_size: int = BASE_NVL_FONT_SIZE
var _active_ruby_font_size: int = RUBY_FONT_SIZE
var _active_adv_line_sep: int = ADV_LINE_SEPARATION
var _active_nvl_line_sep: int = NVL_LINE_SEPARATION
var _active_str_right_pad: float = 22.0
var _has_save_quick_btn: bool = false
var _has_hmwnd: bool = false
var _is_hmwnd: bool = false
var _active_mwnd_skin: String = "sys_mwnd"
var _mwnd_skin_cache: Dictionary = {} # skin_name -> {bg0, bg1, btns}

var _root: Control = null
var _click_catcher: Control = null
var _safe_root: Control = null
var _ui_content: Control = null
var _quick_bar: Control = null

# ADV 底部对话框
var _adv_box: Control = null
var _adv_bg_panel: Panel = null
var _adv_frame_tex_0: TextureRect = null
var _adv_frame_tex_1: TextureRect = null
var _fw_plane: Control = null
var _fw_mask_shader: Shader = null
var _fw_mask_tex: Texture2D = null
var _fw_slots: Dictionary = {} # fw_0..fw_3 预分配固定头像槽位池（0 add_child）

var _speaker_label: Label = null
var _adv_rich: RichTextLabel = null
var _adv_ruby_overlay: Control = null
var _adv_ruby_pool: Array[Label] = []
var _wait_icon: TextureRect = null
const WAIT_ICON_FRAME_SEC := 0.09
var _wait_icon_frames: Array[Texture2D] = []
var _wait_icon_frame_idx: int = 0
var _wait_icon_frame_timer: float = 0.0

# NVL 全屏小说框
var _nvl_box: Control = null
var _nvl_bg: ColorRect = null
var _nvl_rich: RichTextLabel = null
var _nvl_ruby_overlay: Control = null
var _nvl_ruby_pool: Array[Label] = []

# 右下角 6 键 + 语音/隐藏 + 同排紧凑 Log/Menu（全部 BaseButton，零厚重自绘蓝框）
var _quick_buttons: Dictionary = {} # action_id -> BaseButton
var _quick_visuals: Dictionary = {} # action_id -> TextureRect（不裁切原寸贴图子节点，彻底避免 200..205 发光光晕与 100..104 底边裁切）
var _quick_textures: Dictionary = {} # action_id -> {normal, hover, disabled, active, hovered, pressed}
var _mode_badge: Label = null

# 表现层局部渲染状态（非业务状态，唯一真相源仍在 Cs2Runtime）
var _ui_hidden: bool = false
var _frame_visible: bool = true
var _novel_mode: bool = false
var _window_mode: String = "meswnd"
var _is_meswnd02: bool = false
var _hud_enabled: bool = false

# 打字机状态
var _plain_text: String = ""
var _last_nvl_plain: String = ""
var _total_visible_chars: int = 0
var _visible_chars_float: float = 0.0
var _visible_chars_int: int = 0
var _pause_points: Array[Dictionary] = [] # [{char_idx, pause_ms, triggered}]
var _wait_points: Array[Dictionary] = []  # [{char_idx, consumed}]
var _ruby_entries: Array[Dictionary] = [] # [{span_idx, base_start, base_end, base_text, ruby_text, color_hex}]
var _ruby_placements: Array[Dictionary] = [] # [{pool_idx, entry_idx, base_start, base_text, ruby_text, rect, line, wrapped}]
var _vis_char_sizes: PackedInt32Array = PackedInt32Array()
var _vis_char_aligns: PackedStringArray = PackedStringArray()
var _current_spans: Array = []
var _current_base_font_sz: int = BASE_ADV_FONT_SIZE
var _soft_break_ruby_spans: Dictionary = {} # span_idx -> true
var _pause_remaining_sec: float = 0.0
var _waiting_inline_click: bool = false
var _voice_playing: bool = false
var _ruby_layout_dirty: bool = false
var _wait_blink_phase: float = 0.0
var _auto_idle_sec: float = 0.0

# 触控与防穿透手势状态机
var _active_touches: Dictionary = {} # touch_idx -> {start: Vector2, cur: Vector2}
var _gesture_consumed: bool = false
var _mouse_pressed: bool = false
var _mouse_start_pos: Vector2 = Vector2.ZERO
var _mouse_drag_consumed: bool = false


func _ready() -> void:
	layer = 10
	_font = load(FONT_PATH)
	_fw_mask_shader = load(FW_MASK_SHADER_PATH)

	_root = Control.new()
	_root.name = "HudRoot"
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_root)
	_root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	# 1. 最底层全屏透明 ClickCatcher（STOP，仅通过 _gui_input 消费手势与点击）
	_click_catcher = Control.new()
	_click_catcher.name = "ClickCatcher"
	_click_catcher.mouse_filter = Control.MOUSE_FILTER_STOP
	_click_catcher.gui_input.connect(_on_click_catcher_gui_input)
	_root.add_child(_click_catcher)
	_click_catcher.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	# 2. Safe Area 边缘适配容器
	_safe_root = Control.new()
	_safe_root.name = "SafeAreaRoot"
	_safe_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(_safe_root)
	_safe_root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_ui_content = Control.new()
	_ui_content.name = "UiContent"
	_ui_content.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_safe_root.add_child(_ui_content)
	_ui_content.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_build_nvl_box()
	_build_adv_box()
	_build_quick_buttons()
	_apply_safe_area_insets()
	set_hud_enabled(false)


func _build_nvl_box() -> void:
	_nvl_box = Control.new()
	_nvl_box.name = "NvlBox"
	_nvl_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_nvl_box.visible = false
	_ui_content.add_child(_nvl_box)
	_nvl_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_nvl_bg = ColorRect.new()
	_nvl_bg.name = "NvlBackdrop"
	_nvl_bg.color = Color(0.03, 0.04, 0.07, 0.72)
	_nvl_bg.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_nvl_box.add_child(_nvl_bg)
	_nvl_bg.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_nvl_rich = _make_richtext("NvlRichText", Vector2(72.0, 44.0), Vector2(860.0, 484.0), BASE_NVL_FONT_SIZE)
	_nvl_box.add_child(_nvl_rich)

	_nvl_ruby_overlay = Control.new()
	_nvl_ruby_overlay.name = "NvlRubyOverlay"
	_nvl_ruby_overlay.position = _nvl_rich.position
	_nvl_ruby_overlay.size = _nvl_rich.size
	_nvl_ruby_overlay.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_nvl_box.add_child(_nvl_ruby_overlay)
	for i in range(RUBY_POOL_SIZE):
		var lbl := _make_ruby_label("NvlRuby_%d" % i)
		_nvl_ruby_overlay.add_child(lbl)
		_nvl_ruby_pool.append(lbl)


func _build_adv_box() -> void:
	_adv_box = Control.new()
	_adv_box.name = "AdvBox"
	_adv_box.position = Vector2(0.0, 322.0)
	_adv_box.size = Vector2(1024.0, 254.0)
	_adv_box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ui_content.add_child(_adv_box)

	# 兜底半透明花纹底板（若 VFS 加载 sys_mwnd.hg3 成功则叠加在上方增强可读性）
	_adv_bg_panel = Panel.new()
	_adv_bg_panel.name = "AdvFallbackPanel"
	_adv_bg_panel.position = Vector2(58.0, 102.0)
	_adv_bg_panel.size = Vector2(886.0, 148.0)
	_adv_bg_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.05, 0.06, 0.10, 0.78)
	sb.border_color = Color(0.76, 0.80, 0.88, 0.55)
	sb.set_border_width_all(1)
	sb.set_corner_radius_all(4)
	_adv_bg_panel.add_theme_stylebox_override("panel", sb)
	_adv_box.add_child(_adv_bg_panel)

	_adv_frame_tex_0 = TextureRect.new()
	_adv_frame_tex_0.name = "AdvFrameBg0"
	_adv_frame_tex_0.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_adv_frame_tex_0.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_adv_frame_tex_0.stretch_mode = TextureRect.STRETCH_SCALE
	_adv_box.add_child(_adv_frame_tex_0)

	_adv_frame_tex_1 = TextureRect.new()
	_adv_frame_tex_1.name = "AdvFrameBg1"
	_adv_frame_tex_1.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_adv_frame_tex_1.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_adv_frame_tex_1.stretch_mode = TextureRect.STRETCH_SCALE
	_adv_box.add_child(_adv_frame_tex_1)

	# 对话框左侧头像层 FwPlane（位于底框之上、对白文本与菜单弹窗之下，对应 meswnd.fes fpl PRI=60100）
	_fw_plane = Control.new()
	_fw_plane.name = "FwPlane"
	_fw_plane.position = _fpl_rect.position
	_fw_plane.size = _fpl_rect.size
	_fw_plane.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_adv_box.add_child(_fw_plane)
	for i in range(FW_SLOT_COUNT):
		_create_fixed_fw_slot("fw_%d" % i)

	# 说话人名牌（严丝合缝对齐 sys_mwnd#11 @(238, 438)，白字黑描边）
	_speaker_label = Label.new()
	_speaker_label.name = "SpeakerLabel"
	_speaker_label.position = _name_rect.position
	_speaker_label.size = _name_rect.size
	_speaker_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_speaker_label.add_theme_font_override("font", _font)
	_speaker_label.add_theme_font_size_override("font_size", 20)
	_speaker_label.add_theme_color_override("font_color", Color(1.0, 0.98, 0.92, 1.0))
	_speaker_label.add_theme_color_override("font_outline_color", Color(0.05, 0.05, 0.08, 0.95))
	_speaker_label.add_theme_constant_override("outline_size", 4)
	_adv_box.add_child(_speaker_label)

	# 富文本对白区（严丝合缝对齐 sys_mwnd#10 @(246, 464, 648x102)，右侧避让 22px 避免压到翻页角标 @(877, 530)）
	_adv_rich = _make_richtext(
		"AdvRichText",
		_str_rect.position,
		Vector2(maxf(_str_rect.size.x - 22.0, 200.0), _str_rect.size.y),
		BASE_ADV_FONT_SIZE,
		ADV_LINE_SEPARATION
	)
	_adv_box.add_child(_adv_rich)

	_adv_ruby_overlay = Control.new()
	_adv_ruby_overlay.name = "AdvRubyOverlay"
	_adv_ruby_overlay.position = _adv_rich.position
	_adv_ruby_overlay.size = _adv_rich.size
	_adv_ruby_overlay.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_adv_box.add_child(_adv_ruby_overlay)
	for i in range(RUBY_POOL_SIZE):
		var lbl := _make_ruby_label("AdvRuby_%d" % i)
		_adv_ruby_overlay.add_child(lbl)
		_adv_ruby_pool.append(lbl)

	# 翻页等待图标（严格对齐 sys_mwnd#13 @(877, 530)，优先加载 click.hg3 真实帧，缺省回退 ▼）
	_wait_icon = TextureRect.new()
	_wait_icon.name = "WaitClickIcon"
	_wait_icon.position = _click_rect.position
	_wait_icon.size = _click_rect.size
	_wait_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_wait_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	_wait_icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_wait_icon.visible = false
	_adv_box.add_child(_wait_icon)

	var wait_glyph := Label.new()
	wait_glyph.name = "WaitGlyph"
	wait_glyph.text = "▼"
	wait_glyph.set_anchors_preset(Control.PRESET_FULL_RECT)
	wait_glyph.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	wait_glyph.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	wait_glyph.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		wait_glyph.add_theme_font_override("font", _font)
	wait_glyph.add_theme_font_size_override("font_size", 15)
	wait_glyph.add_theme_color_override("font_color", Color(1.0, 0.94, 0.72, 0.95))
	wait_glyph.add_theme_color_override("font_outline_color", Color(0.05, 0.05, 0.08, 0.95))
	wait_glyph.add_theme_constant_override("outline_size", 3)
	_wait_icon.add_child(wait_glyph)

	# Skip / Auto 状态角标（位于人名右侧、Log/Menu 左侧，绝不冲出对话框顶边）
	_mode_badge = Label.new()
	_mode_badge.name = "ModeBadge"
	_mode_badge.position = Vector2(618.0, 112.0)
	_mode_badge.size = Vector2(122.0, 24.0)
	_mode_badge.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_mode_badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		_mode_badge.add_theme_font_override("font", _font)
	_mode_badge.add_theme_font_size_override("font_size", 14)
	_mode_badge.add_theme_color_override("font_color", Color(1.0, 0.85, 0.35, 1.0))
	_mode_badge.add_theme_color_override("font_outline_color", Color(0.0, 0.0, 0.0, 0.9))
	_mode_badge.add_theme_constant_override("outline_size", 3)
	_mode_badge.visible = false
	_adv_box.add_child(_mode_badge)


func _create_fixed_fw_slot(slot_key: String) -> void:
	var root := Control.new()
	root.name = "FwSlot_%s" % slot_key
	root.visible = false
	root.mouse_filter = Control.MOUSE_FILTER_IGNORE

	var shake_pivot := Control.new()
	shake_pivot.name = "ShakePivot"
	shake_pivot.position = Vector2.ZERO
	shake_pivot.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(shake_pivot)

	var main_tex := TextureRect.new()
	main_tex.name = "MainSprite"
	main_tex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	main_tex.stretch_mode = TextureRect.STRETCH_SCALE
	main_tex.mouse_filter = Control.MOUSE_FILTER_IGNORE
	shake_pivot.add_child(main_tex)

	_fw_plane.add_child(root)

	var mat_main: ShaderMaterial = null
	if _fw_mask_shader != null:
		mat_main = ShaderMaterial.new()
		mat_main.shader = _fw_mask_shader

	_fw_slots[slot_key] = {
		"root": root,
		"shake_pivot": shake_pivot,
		"sprite": main_tex,
		"mat_main": mat_main,
		"active": false,
		"asset": "",
		"meta": {},
		"tween": null,
		"shake_tween": null,
		"color_mode": 0,
		"tone_rgb": Vector3(1.0, 1.0, 1.0),
	}


func _build_quick_buttons() -> void:
	# 与 AdvBox 共享同一 (1024x254) 坐标系基准，所有控件均位于 y >= 428（对话框顶边 y=422 内），绝不冲顶遮挡天空！
	_quick_bar = Control.new()
	_quick_bar.name = "QuickBar"
	_quick_bar.position = Vector2(0.0, _mwnd_py)
	_quick_bar.size = _mwnd_canvas_size
	_quick_bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_ui_content.add_child(_quick_bar)

	# 1. 右下角 6 键 TextureButton（挂载 UPDATE01.INT/sys_mwnd.hg3 原寸三态 100..105 / 200..205 / 300..305，不裁切光晕）
	for spec in QUICK_BTN_SPECS:
		var aid: String = str(spec["id"])
		var r: Rect2 = spec["rect"]
		var tbtn := TextureButton.new()
		tbtn.name = "QuickBtn_%s" % aid
		tbtn.position = r.position
		tbtn.size = r.size
		tbtn.clip_contents = false
		tbtn.ignore_texture_size = true
		tbtn.mouse_filter = Control.MOUSE_FILTER_STOP
		tbtn.focus_mode = Control.FOCUS_NONE
		var vtex := TextureRect.new()
		vtex.name = "VisualTex"
		vtex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		vtex.stretch_mode = TextureRect.STRETCH_SCALE
		vtex.mouse_filter = Control.MOUSE_FILTER_IGNORE
		tbtn.add_child(vtex)
		tbtn.mouse_entered.connect(_on_tex_btn_hover_changed.bind(aid, true))
		tbtn.mouse_exited.connect(_on_tex_btn_hover_changed.bind(aid, false))
		tbtn.button_down.connect(_on_tex_btn_press_changed.bind(aid, true))
		tbtn.button_up.connect(_on_tex_btn_press_changed.bind(aid, false))
		tbtn.gui_input.connect(_on_quick_btn_gui_input.bind(aid))
		_quick_bar.add_child(tbtn)
		_quick_buttons[aid] = tbtn
		_quick_visuals[aid] = vtex

	# 2. 对话框右上檐原厂功能图标 TextureButton（语音重播 107/207 + 隐藏窗口 106/206 + 预建第 9 键 108/208/308 `_SYS_SAVE`，0 add_child）
	var icon_specs: Array = []
	icon_specs.append_array(QUICK_ICON_SPECS)
	icon_specs.append(QUICK_SAVE_ICON_SPEC)
	for ispec in icon_specs:
		var iid: String = str(ispec["id"])
		var ir: Rect2 = ispec["rect"]
		var ibtn := TextureButton.new()
		ibtn.name = "QuickBtn_%s" % iid
		ibtn.position = ir.position
		ibtn.size = ir.size
		ibtn.clip_contents = false
		ibtn.ignore_texture_size = true
		ibtn.mouse_filter = Control.MOUSE_FILTER_STOP
		ibtn.focus_mode = Control.FOCUS_NONE
		if iid == "save":
			ibtn.visible = false
		var ivtex := TextureRect.new()
		ivtex.name = "VisualTex"
		ivtex.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		ivtex.stretch_mode = TextureRect.STRETCH_SCALE
		ivtex.mouse_filter = Control.MOUSE_FILTER_IGNORE
		ibtn.add_child(ivtex)
		ibtn.mouse_entered.connect(_on_tex_btn_hover_changed.bind(iid, true))
		ibtn.mouse_exited.connect(_on_tex_btn_hover_changed.bind(iid, false))
		ibtn.button_down.connect(_on_tex_btn_press_changed.bind(iid, true))
		ibtn.button_up.connect(_on_tex_btn_press_changed.bind(iid, false))
		ibtn.gui_input.connect(_on_quick_btn_gui_input.bind(iid))
		_quick_bar.add_child(ibtn)
		_quick_buttons[iid] = ibtn
		_quick_visuals[iid] = ivtex

	# 3. 同排紧凑 Log / Menu 小图标（位于 y=426~452 对话框右上檐内，给第 1 行 Ruby 留出呼吸间距，零深蓝方框）
	var extra_hud_specs := [
		{"id": "log",  "label": "履历", "rect": Rect2(746.0, 104.0, 54.0, 26.0)},
		{"id": "menu", "label": "菜单", "rect": Rect2(802.0, 104.0, 54.0, 26.0)},
	]
	for espec in extra_hud_specs:
		var eid: String = str(espec["id"])
		var er: Rect2 = espec["rect"]
		var ebtn := Button.new()
		ebtn.name = "QuickBtn_%s" % eid
		ebtn.text = str(espec["label"])
		ebtn.position = er.position
		ebtn.size = er.size
		ebtn.mouse_filter = Control.MOUSE_FILTER_STOP
		ebtn.focus_mode = Control.FOCUS_NONE
		if _font != null:
			ebtn.add_theme_font_override("font", _font)
		ebtn.add_theme_font_size_override("font_size", 15)
		ebtn.add_theme_color_override("font_color", Color(0.96, 0.97, 1.0, 0.94))
		ebtn.add_theme_color_override("font_hover_color", Color(1.0, 0.90, 0.45, 1.0))
		ebtn.add_theme_color_override("font_pressed_color", Color(1.0, 0.78, 0.25, 1.0))
		ebtn.add_theme_color_override("font_outline_color", Color(0.04, 0.04, 0.08, 0.96))
		ebtn.add_theme_constant_override("outline_size", 4)
		_apply_compact_ghost_btn_style(ebtn)
		ebtn.gui_input.connect(_on_quick_btn_gui_input.bind(eid))
		_quick_bar.add_child(ebtn)
		_quick_buttons[eid] = ebtn


func _apply_compact_ghost_btn_style(btn: Button) -> void:
	var normal := StyleBoxFlat.new()
	normal.bg_color = Color(0.0, 0.0, 0.0, 0.0)
	normal.border_color = Color(0.0, 0.0, 0.0, 0.0)
	normal.set_border_width_all(0)
	normal.set_corner_radius_all(3)
	normal.content_margin_left = 4
	normal.content_margin_right = 4
	normal.content_margin_top = 1
	normal.content_margin_bottom = 1

	var hover := normal.duplicate()
	hover.bg_color = Color(1.0, 0.92, 0.55, 0.16)
	hover.border_color = Color(1.0, 0.90, 0.50, 0.55)
	hover.set_border_width_all(1)

	var pressed := hover.duplicate()
	pressed.bg_color = Color(1.0, 0.85, 0.35, 0.28)

	btn.add_theme_stylebox_override("normal", normal)
	btn.add_theme_stylebox_override("hover", hover)
	btn.add_theme_stylebox_override("pressed", pressed)


func _make_richtext(node_name: String, pos: Vector2, sz: Vector2, font_sz: int, line_sep: int = NVL_LINE_SEPARATION) -> RichTextLabel:
	var r := RichTextLabel.new()
	r.name = node_name
	r.position = pos
	r.size = sz
	r.bbcode_enabled = true
	r.scroll_active = false
	r.fit_content = false
	r.autowrap_mode = TextServer.AUTOWRAP_ARBITRARY
	r.mouse_filter = Control.MOUSE_FILTER_IGNORE
	if _font != null:
		r.add_theme_font_override("normal_font", _font)
		r.add_theme_font_override("bold_font", _font)
	r.add_theme_font_size_override("normal_font_size", font_sz)
	r.add_theme_font_size_override("bold_font_size", font_sz)
	r.add_theme_color_override("default_color", Color(0.98, 0.98, 0.99, 1.0))
	r.add_theme_color_override("font_outline_color", Color(0.04, 0.04, 0.08, 0.95))
	r.add_theme_constant_override("outline_size", 3)
	r.add_theme_constant_override("line_separation", line_sep)
	return r


func _make_ruby_label(node_name: String) -> Label:
	var lbl := Label.new()
	lbl.name = node_name
	lbl.visible = false
	lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	if _font != null:
		lbl.add_theme_font_override("font", _font)
	lbl.add_theme_font_size_override("font_size", RUBY_FONT_SIZE)
	lbl.add_theme_color_override("font_color", Color(1.0, 0.96, 0.84, 1.0))
	lbl.add_theme_color_override("font_outline_color", Color(0.03, 0.03, 0.06, 0.95))
	lbl.add_theme_constant_override("outline_size", 2)
	return lbl


func setup(runtime_node: Node, logical_w: int, logical_h: int) -> void:
	_runtime = runtime_node
	_logical_size = Vector2(float(logical_w), float(logical_h))
	_load_vfs_ui_assets()
	_apply_safe_area_insets()
	sync_mode_buttons()


## 从 VFS 实时加载当前 Profile 对应的对话框贴图（sys_mwnd.hg3 / sys_hmwnd.hg3 / sys_mwnd_fmask.hg3），并按画布规格参数化排版。
func _load_vfs_ui_assets() -> void:
	if _runtime == null:
		return
	_mwnd_skin_cache.clear()
	_quick_textures.clear()
	_is_hmwnd = false
	_active_mwnd_skin = "sys_mwnd"
	_has_hmwnd = false
	_has_save_quick_btn = false

	# 1. 读取跨部动态布局度量（PY / fbase / fpl / str / name / click / fw_y_bias / 8~9 键 / has_hmwnd）
	if _runtime.has_method("get_hud_layout_metrics"):
		var m: Dictionary = _runtime.call("get_hud_layout_metrics")
		if bool(m.get("ok", false)):
			_mwnd_canvas_size = Vector2(float(m.get("mwnd_canvas_w", 1024)), float(m.get("mwnd_canvas_h", 254)))
			_mwnd_py = float(m.get("py", _logical_size.y - _mwnd_canvas_size.y))
			_fw_y_bias = float(m.get("fw_y_bias", -160))
			_has_hmwnd = bool(m.get("has_hmwnd", false))
			_fbase_pos = Vector2(float(m.get("fbase_x", 96)), float(m.get("fbase_y", 1)))
			_fpl_rect = Rect2(
				float(m.get("fpl_x", 0)),
				float(m.get("fpl_y", 3)),
				float(m.get("fpl_w", 231)),
				float(m.get("fpl_h", 251))
			)
			_str_rect = Rect2(
				float(m.get("str_x", 246)),
				float(m.get("str_y", 142)),
				float(m.get("str_w", 648)),
				float(m.get("str_h", 102))
			)
			_name_rect = Rect2(
				float(m.get("name_x", 238)),
				float(m.get("name_y", 116)),
				float(m.get("name_w", 312)),
				float(m.get("name_h", 27))
			)
			_click_rect = Rect2(
				float(m.get("click_x", 877)),
				float(m.get("click_y", 208)),
				float(m.get("click_w", 37)),
				float(m.get("click_h", 37))
			)

			_apply_layout_preset(_mwnd_canvas_size.x > 1024.0)

			var bm: Variant = m.get("btn_metrics", {})
			_has_save_quick_btn = (bm is Dictionary) and (bm as Dictionary).has("108")
			if _quick_buttons.has("save"):
				(_quick_buttons["save"] as CanvasItem).visible = _has_save_quick_btn and not _novel_mode

			_adv_box.size = _mwnd_canvas_size
			_quick_bar.size = _mwnd_canvas_size
			if _adv_bg_panel != null:
				var sx := _mwnd_canvas_size.x / 1024.0
				var sy := _mwnd_canvas_size.y / 254.0
				_adv_bg_panel.position = Vector2(roundf(58.0 * sx), roundf(102.0 * sy))
				_adv_bg_panel.size = Vector2(roundf(886.0 * sx), roundf(148.0 * sy))
			_fw_plane.position = _fpl_rect.position
			_fw_plane.size = _fpl_rect.size
			_speaker_label.position = _name_rect.position
			_speaker_label.size = _name_rect.size
			_adv_rich.position = _str_rect.position
			_adv_rich.size = Vector2(maxf(_str_rect.size.x - _active_str_right_pad, 200.0), _str_rect.size.y)
			_adv_ruby_overlay.position = _adv_rich.position
			_adv_ruby_overlay.size = _adv_rich.size
			_wait_icon.position = _click_rect.position
			_wait_icon.size = _click_rect.size
			_apply_dynamic_btn_hotspots(bm)

	if not _runtime.has_method("load_ui_hg3_entry"):
		return

	# 2. 对话框皮肤贴图（底框 + 6 键 + 语音/隐藏/可选第 9 键 _SYS_SAVE）
	_apply_mwnd_skin("sys_mwnd")

	# 3. 头像 Alpha 羽化遮罩 sys_mwnd_fmask.hg3#0
	_fw_mask_tex = null
	var fmask_res: Dictionary = _runtime.call("load_ui_hg3_entry", "sys_mwnd_fmask", 0)
	if bool(fmask_res.get("ok", false)):
		_fw_mask_tex = fmask_res.get("texture", null)

	# 4. 翻页角标（G1/G2 为 click.hg3，G3 为 sys_click.hg3；加载原生 8 帧循环动画序列 0..7）
	_wait_icon.texture = null
	_wait_icon_frames.clear()
	_wait_icon_frame_idx = 0
	_wait_icon_frame_timer = 0.0
	var wait_glyph := _wait_icon.get_node_or_null("WaitGlyph")
	if wait_glyph != null:
		wait_glyph.visible = true
	var click_asset := "click"
	var click_res: Dictionary = _runtime.call("load_ui_hg3_entry", click_asset, 0)
	if not bool(click_res.get("ok", false)):
		click_asset = "sys_click"
		click_res = _runtime.call("load_ui_hg3_entry", click_asset, 0)
	if bool(click_res.get("ok", false)):
		var wtex: Texture2D = click_res.get("texture", null)
		if wtex != null:
			_wait_icon_frames.append(wtex)
			for fidx in range(1, 16):
				var fr: Dictionary = _runtime.call("load_ui_hg3_entry", click_asset, fidx)
				if not bool(fr.get("ok", false)):
					break
				var ftex: Texture2D = fr.get("texture", null)
				if ftex != null:
					_wait_icon_frames.append(ftex)
			_wait_icon.texture = _wait_icon_frames[0]
			_wait_icon.modulate.a = 1.0
			if wait_glyph != null:
				wait_glyph.visible = false


func _apply_layout_preset(is_720p: bool) -> void:
	_is_720p_layout = is_720p
	var p: Dictionary = LAYOUT_PRESET_720P if is_720p else LAYOUT_PRESET_576P
	_active_adv_font_size = int(p["adv_font_size"])
	_active_nvl_font_size = int(p["nvl_font_size"])
	_active_ruby_font_size = int(p["ruby_font_size"])
	_active_adv_line_sep = int(p["adv_line_sep"])
	_active_nvl_line_sep = int(p["nvl_line_sep"])
	_active_str_right_pad = float(p["str_right_pad"])

	if _speaker_label != null:
		_speaker_label.add_theme_font_size_override("font_size", int(p["speaker_font_size"]))
	if _adv_rich != null:
		_adv_rich.add_theme_font_size_override("normal_font_size", _active_adv_font_size)
		_adv_rich.add_theme_font_size_override("bold_font_size", _active_adv_font_size)
		_adv_rich.add_theme_constant_override("line_separation", _active_adv_line_sep)
	if _nvl_rich != null:
		_nvl_rich.add_theme_font_size_override("normal_font_size", _active_nvl_font_size)
		_nvl_rich.add_theme_font_size_override("bold_font_size", _active_nvl_font_size)
		_nvl_rich.add_theme_constant_override("line_separation", _active_nvl_line_sep)
	for lbl in _adv_ruby_pool:
		lbl.add_theme_font_size_override("font_size", _active_ruby_font_size)
	for lbl in _nvl_ruby_pool:
		lbl.add_theme_font_size_override("font_size", _active_ruby_font_size)
	if _mode_badge != null:
		_mode_badge.add_theme_font_size_override("font_size", int(p["badge_font"]))
		_mode_badge.size = Vector2(float(p["badge_width"]), 28.0 if is_720p else 24.0)
	for eid in ["log", "menu"]:
		if _quick_buttons.has(eid):
			var eb := _quick_buttons[eid] as Button
			if eb != null:
				eb.add_theme_font_size_override("font_size", int(p["extra_btn_font"]))


func _load_mwnd_skin_bundle(skin_name: String) -> Dictionary:
	if _mwnd_skin_cache.has(skin_name):
		return _mwnd_skin_cache[skin_name]
	var bg0: Dictionary = _runtime.call("load_ui_hg3_entry", skin_name, 1)
	var bg1: Dictionary = _runtime.call("load_ui_hg3_entry", skin_name, 2)
	var btns: Dictionary = {}
	var all_tex_specs: Array = []
	all_tex_specs.append_array(QUICK_BTN_SPECS)
	all_tex_specs.append_array(QUICK_ICON_SPECS)
	if _has_save_quick_btn:
		all_tex_specs.append(QUICK_SAVE_ICON_SPEC)
	for spec in all_tex_specs:
		var aid: String = str(spec["id"])
		var entry_n := _load_btn_state_entry(skin_name, int(spec["entry_n"]))
		var entry_h := _load_btn_state_entry(skin_name, int(spec["entry_h"]))
		var entry_d := _load_btn_state_entry(skin_name, int(spec["entry_p"]))
		# 检测实盘 2x2@(0,0) 全透明占位禁用贴图（如 G3 sys_mwnd#308），禁用时直接隐藏而非半透明残留
		var is_placeholder_disabled := (
			int(spec["entry_p"]) != int(spec["entry_n"])
			and not entry_d.is_empty()
			and float(entry_d.get("w", 0)) <= 4.0
			and float(entry_d.get("h", 0)) <= 4.0
		)
		if is_placeholder_disabled:
			entry_d = {}
		if not entry_n.is_empty():
			btns[aid] = {
				"normal": entry_n,
				"hover": entry_h if not entry_h.is_empty() else entry_n,
				"disabled": entry_d if not entry_d.is_empty() else entry_n,
				"has_disabled_tex": (not entry_d.is_empty()) and int(spec["entry_p"]) != int(spec["entry_n"]),
				"hide_when_disabled": is_placeholder_disabled,
			}
	var bundle := {"bg0": bg0, "bg1": bg1, "btns": btns}
	_mwnd_skin_cache[skin_name] = bundle
	return bundle


## 动态切换对话框皮肤（sys_mwnd <-> sys_hmwnd），运行期严格 0 add_child。
func _apply_mwnd_skin(skin_name: String) -> void:
	if _runtime == null or not _runtime.has_method("load_ui_hg3_entry"):
		return
	var target := skin_name
	var bundle := _load_mwnd_skin_bundle(target)
	var bg0: Dictionary = bundle.get("bg0", {})
	if not bool(bg0.get("ok", false)) and target != "sys_mwnd":
		target = "sys_mwnd"
		bundle = _load_mwnd_skin_bundle(target)
		bg0 = bundle.get("bg0", {})

	_active_mwnd_skin = target
	if bool(bg0.get("ok", false)) and bg0.get("texture", null) != null:
		var tex0: Texture2D = bg0.get("texture", null)
		_adv_frame_tex_0.texture = tex0
		_adv_frame_tex_0.position = Vector2(float(bg0.get("offset_x", 65)), float(bg0.get("offset_y", 100)))
		_adv_frame_tex_0.size = Vector2(float(bg0.get("width", 887)), float(bg0.get("height", 154)))
		_adv_frame_tex_0.visible = true
		_adv_bg_panel.visible = false
	else:
		_adv_frame_tex_0.texture = null
		_adv_frame_tex_0.visible = false
		_adv_bg_panel.visible = true

	var bg1: Dictionary = bundle.get("bg1", {})
	if bool(bg1.get("ok", false)) and bg1.get("texture", null) != null:
		var tex1: Texture2D = bg1.get("texture", null)
		_adv_frame_tex_1.texture = tex1
		_adv_frame_tex_1.position = Vector2(float(bg1.get("offset_x", 66)), float(bg1.get("offset_y", 100)))
		_adv_frame_tex_1.size = Vector2(float(bg1.get("width", 816)), float(bg1.get("height", 154)))
		_adv_frame_tex_1.visible = true
	else:
		_adv_frame_tex_1.texture = null
		_adv_frame_tex_1.visible = false

	var btns: Dictionary = bundle.get("btns", {})
	for aid in btns:
		var bdata: Dictionary = btns[aid]
		var prev_info: Dictionary = _quick_textures.get(aid, {})
		_quick_textures[aid] = {
			"normal": bdata["normal"],
			"hover": bdata["hover"],
			"disabled": bdata["disabled"],
			"has_disabled_tex": bool(bdata["has_disabled_tex"]),
			"hide_when_disabled": bool(bdata.get("hide_when_disabled", false)),
			"active": bool(prev_info.get("active", false)),
			"hovered": bool(prev_info.get("hovered", false)),
			"pressed": bool(prev_info.get("pressed", false)),
		}
		_refresh_tex_btn_visual(aid)
	_refresh_dialog_opacity()


## 按 `sys_mwnd.hg3` 元数据动态计算 6 键与右上檐图标的无缝贴边热区（独立支持 576p 8 键与 720p 9 键，零硬编码）。
func _apply_dynamic_btn_hotspots(btn_metrics: Variant) -> void:
	if not (btn_metrics is Dictionary) or (btn_metrics as Dictionary).is_empty():
		return
	var bm: Dictionary = btn_metrics
	# 1. 右下角 6 键（100..105）：以相邻按钮垂直中线无缝切分，右边贴齐 _mwnd_canvas_size.x，底边贴齐 _mwnd_canvas_size.y
	var raw_six: Array[Dictionary] = []
	var all_six_ok := true
	for spec in QUICK_BTN_SPECS:
		var eid_key := str(int(spec["entry_n"]))
		if not bm.has(eid_key):
			all_six_ok = false
			break
		var m: Dictionary = bm[eid_key]
		raw_six.append({
			"id": str(spec["id"]),
			"x": float(m.get("x", 938)),
			"y": float(m.get("y", 113)),
			"w": float(m.get("w", 70)),
			"h": float(m.get("h", 23)),
		})
	if all_six_ok and raw_six.size() == 6:
		var min_x: float = raw_six[0]["x"]
		for item in raw_six:
			min_x = minf(min_x, float(item["x"]))
		var hit_x := maxf(min_x - 4.0, 0.0)
		var hit_w := maxf(_mwnd_canvas_size.x - hit_x, 48.0)
		var centers: Array[float] = []
		for item in raw_six:
			centers.append(float(item["y"]) + float(item["h"]) * 0.5)
		for i in range(6):
			var aid: String = str(raw_six[i]["id"])
			var top_y: float = maxf(float(raw_six[0]["y"]) - 3.0, 100.0) if i == 0 else roundf((centers[i - 1] + centers[i]) * 0.5)
			var bot_y: float = _mwnd_canvas_size.y if i == 5 else roundf((centers[i] + centers[i + 1]) * 0.5)
			var btn := _quick_buttons.get(aid, null) as Control
			if btn != null:
				btn.position = Vector2(hit_x, top_y)
				btn.size = Vector2(hit_w, maxf(bot_y - top_y, 18.0))

	# 2. 右上檐功能图标热区：
	#    - 9 键布局（含 108 `_SYS_SAVE`）：voice(107) | save(108) | hide(106) 三枚无缝切分，左侧排布 720p 履历/菜单
	#    - 8 键布局（无 108）：保持 G1/G2 原有 voice(107) | hide(106) 与 576p 履历/菜单完全不动
	if bm.has("107") and bm.has("106"):
		var m107: Dictionary = bm["107"]
		var m106: Dictionary = bm["106"]
		var v_x := float(m107.get("x", 863))
		var v_y := float(m107.get("y", 110))
		var v_w := float(m107.get("w", 27))
		var v_h := float(m107.get("h", 27))
		var h_x := float(m106.get("x", 899))
		var h_y := float(m106.get("y", 111))
		var h_w := float(m106.get("w", 24))
		var h_h := float(m106.get("h", 25))
		var v_left := maxf(v_x - 5.0, 0.0)
		var right_limit: float = (_quick_buttons["skip"] as Control).position.x if _quick_buttons.has("skip") else (h_x + h_w + 6.0)

		if bm.has("108"):
			var m108: Dictionary = bm["108"]
			var s_x := float(m108.get("x", 1074))
			var s_y := float(m108.get("y", 130))
			var s_w := float(m108.get("w", 43))
			var s_h := float(m108.get("h", 28))
			var top_ic := maxf(minf(minf(v_y, s_y), h_y) - 4.0, 100.0)
			var ic_h := maxf(maxf(maxf(v_h, s_h), h_h) + 8.0, 34.0)
			var mid_vs: float = roundf((v_x + v_w + s_x) * 0.5)
			var mid_sh: float = roundf((s_x + s_w + h_x) * 0.5)
			if _quick_buttons.has("voice"):
				var vb := _quick_buttons["voice"] as Control
				vb.position = Vector2(v_left, top_ic)
				vb.size = Vector2(maxf(mid_vs - v_left, 28.0), ic_h)
			if _quick_buttons.has("save"):
				var sb := _quick_buttons["save"] as Control
				sb.position = Vector2(mid_vs, top_ic)
				sb.size = Vector2(maxf(mid_sh - mid_vs, 32.0), ic_h)
			if _quick_buttons.has("hide"):
				var hb := _quick_buttons["hide"] as Control
				hb.position = Vector2(mid_sh, top_ic)
				hb.size = Vector2(maxf(right_limit - mid_sh, 28.0), ic_h)
			var preset: Dictionary = LAYOUT_PRESET_720P if _is_720p_layout else LAYOUT_PRESET_576P
			var esz: Vector2 = preset["extra_btn_size"]
			var gap := 4.0
			if _quick_buttons.has("menu"):
				var mb := _quick_buttons["menu"] as Control
				mb.position = Vector2(maxf(v_left - esz.x - gap, 0.0), maxf(top_ic + 2.0, 100.0))
				mb.size = esz
			if _quick_buttons.has("log"):
				var lb := _quick_buttons["log"] as Control
				lb.position = Vector2(maxf(v_left - (esz.x + gap) * 2.0, 0.0), maxf(top_ic + 2.0, 100.0))
				lb.size = esz
			if _mode_badge != null:
				var bw := float(preset["badge_width"])
				_mode_badge.position = Vector2(maxf(v_left - (esz.x + gap) * 2.0 - bw - 10.0, 0.0), maxf(top_ic + 6.0, 106.0))
		else:
			var mid_x: float = roundf((v_x + v_w + h_x) * 0.5)
			var top_ic := maxf(minf(v_y, h_y) - 4.0, 100.0)
			var ic_h := maxf(maxf(v_h, h_h) + 7.0, 30.0)
			if _quick_buttons.has("voice"):
				var vb := _quick_buttons["voice"] as Control
				vb.position = Vector2(v_left, top_ic)
				vb.size = Vector2(maxf(mid_x - v_left, 28.0), ic_h)
			if _quick_buttons.has("hide"):
				var hb := _quick_buttons["hide"] as Control
				hb.position = Vector2(mid_x, top_ic)
				hb.size = Vector2(maxf(right_limit - mid_x, 28.0), ic_h)
			if _quick_buttons.has("menu"):
				var mb := _quick_buttons["menu"] as Control
				mb.position = Vector2(maxf(v_left - 56.0, 0.0), maxf(top_ic - 2.0, 100.0))
				mb.size = Vector2(54.0, 26.0)
			if _quick_buttons.has("log"):
				var lb := _quick_buttons["log"] as Control
				lb.position = Vector2(maxf(v_left - 112.0, 0.0), maxf(top_ic - 2.0, 100.0))
				lb.size = Vector2(54.0, 26.0)
			if _mode_badge != null:
				_mode_badge.position = Vector2(maxf(v_left - 240.0, 0.0), maxf(top_ic + 6.0, 106.0))


func _load_btn_state_entry(skin_name: String, entry_id: int) -> Dictionary:
	var res: Dictionary = _runtime.call("load_ui_hg3_entry", skin_name, entry_id)
	if not bool(res.get("ok", false)):
		return {}
	var tex: Texture2D = res.get("texture", null)
	if tex == null:
		return {}
	return {
		"texture": tex,
		"ox": float(res.get("offset_x", 0)),
		"oy": float(res.get("offset_y", 0)),
		"w": float(res.get("width", tex.get_width())),
		"h": float(res.get("height", tex.get_height())),
	}


func _on_tex_btn_hover_changed(action_id: String, hovered: bool) -> void:
	if _quick_textures.has(action_id):
		_quick_textures[action_id]["hovered"] = hovered
		_refresh_tex_btn_visual(action_id)


func _on_tex_btn_press_changed(action_id: String, pressed: bool) -> void:
	if _quick_textures.has(action_id):
		_quick_textures[action_id]["pressed"] = pressed
		_refresh_tex_btn_visual(action_id)


func _refresh_tex_btn_visual(action_id: String) -> void:
	if not _quick_buttons.has(action_id) or not _quick_visuals.has(action_id) or not _quick_textures.has(action_id):
		return
	var tbtn := _quick_buttons[action_id] as TextureButton
	var vtex := _quick_visuals[action_id] as TextureRect
	var info: Dictionary = _quick_textures[action_id]
	if tbtn == null or vtex == null:
		return
	var chosen: Dictionary
	var alpha := 1.0
	if tbtn.disabled:
		info["hovered"] = false
		info["pressed"] = false
		if bool(info.get("hide_when_disabled", false)):
			vtex.visible = false
			vtex.texture = null
			tbtn.visible = false
			return
		vtex.visible = true
		chosen = info["disabled"]
		alpha = 0.85 if bool(info.get("has_disabled_tex", false)) else 0.45
	else:
		vtex.visible = true
		if action_id == "save":
			tbtn.visible = _has_save_quick_btn and not _novel_mode
		elif bool(info.get("hide_when_disabled", false)):
			tbtn.visible = true
		if bool(info.get("active", false)) or bool(info.get("hovered", false)):
			chosen = info["hover"]
			alpha = 0.88 if bool(info.get("pressed", false)) else 1.0
		elif bool(info.get("pressed", false)):
			chosen = info["hover"]
			alpha = 0.88
		else:
			chosen = info["normal"]
			alpha = 1.0
	var tex: Texture2D = chosen.get("texture", null)
	vtex.texture = tex
	vtex.position = Vector2(float(chosen.get("ox", 0.0)) - tbtn.position.x, float(chosen.get("oy", 0.0)) - tbtn.position.y)
	vtex.size = Vector2(float(chosen.get("w", 0.0)), float(chosen.get("h", 0.0)))
	vtex.modulate = Color(1.0, 1.0, 1.0, alpha)


func _apply_safe_area_insets() -> void:
	if _safe_root == null:
		return
	var inset_l := 0.0
	var inset_t := 0.0
	var inset_r := 0.0
	var inset_b := 0.0
	if _use_debug_safe_insets:
		inset_l = _safe_insets.x
		inset_t = _safe_insets.y
		inset_r = _safe_insets.z
		inset_b = _safe_insets.w
	elif OS.has_feature("mobile"):
		# 仅在移动端（iOS/Android）按真实屏幕 Safe Area 收缩边距，避免 PC 桌面任务栏干扰
		var screen_sz := Vector2(DisplayServer.screen_get_size())
		var safe := DisplayServer.get_display_safe_area()
		if screen_sz.x > 0.0 and screen_sz.y > 0.0 and safe.size.x > 0 and safe.size.y > 0:
			var scale_x := _logical_size.x / screen_sz.x
			var scale_y := _logical_size.y / screen_sz.y
			inset_l = clampf(float(safe.position.x) * scale_x, 0.0, 64.0)
			inset_t = clampf(float(safe.position.y) * scale_y, 0.0, 40.0)
			inset_r = clampf((screen_sz.x - float(safe.end.x)) * scale_x, 0.0, 64.0)
			inset_b = clampf((screen_sz.y - float(safe.end.y)) * scale_y, 0.0, 40.0)
	_safe_insets = Vector4(inset_l, inset_t, inset_r, inset_b)
	_safe_root.offset_left = inset_l
	_safe_root.offset_top = inset_t
	_safe_root.offset_right = -inset_r
	_safe_root.offset_bottom = -inset_b
	_relayout_for_viewport()


## 供自动化测试在 PC 端模拟 iOS 刘海屏 Safe Area 边距，校验 6 键与对话框零越界/零裁切。
func set_debug_safe_insets(left: float, top: float, right: float, bottom: float) -> void:
	_use_debug_safe_insets = (left > 0.0 or top > 0.0 or right > 0.0 or bottom > 0.0)
	_safe_insets = Vector4(maxf(left, 0.0), maxf(top, 0.0), maxf(right, 0.0), maxf(bottom, 0.0))
	_apply_safe_area_insets()


## 按当前逻辑分辨率（1024x576 或 G3 1280x720）与 Safe Area 同步自适应排版 AdvBox / QuickBar / NvlBox。
func _relayout_for_viewport() -> void:
	var safe_w := maxf(_logical_size.x - _safe_insets.x - _safe_insets.z, 320.0)
	var safe_h := maxf(_logical_size.y - _safe_insets.y - _safe_insets.w, 180.0)
	var mw_w := maxf(_mwnd_canvas_size.x, 1.0)
	var mw_h := maxf(_mwnd_canvas_size.y, 1.0)
	var ui_scale := minf(safe_w / mw_w, safe_h / maxf(_logical_size.y, 1.0))
	var box_pos := Vector2(
		(safe_w - mw_w * ui_scale) * 0.5,
		safe_h - mw_h * ui_scale
	)

	if _adv_box != null:
		_adv_box.scale = Vector2(ui_scale, ui_scale)
		_adv_box.position = box_pos

	if _quick_bar != null:
		_quick_bar.scale = Vector2(ui_scale, ui_scale)
		_quick_bar.position = box_pos

	if _nvl_rich != null and _nvl_ruby_overlay != null:
		var sx := safe_w / 1024.0
		var sy := safe_h / 576.0
		_nvl_rich.position = Vector2(72.0 * sx, 44.0 * sy)
		_nvl_rich.size = Vector2(maxf(safe_w - 164.0 * sx, 200.0), maxf(safe_h - 92.0 * sy, 120.0))
		_nvl_ruby_overlay.position = _nvl_rich.position
		_nvl_ruby_overlay.size = _nvl_rich.size
		_ruby_layout_dirty = true


func set_voice_playing(playing: bool) -> void:
	_voice_playing = playing


func set_hud_enabled(enabled: bool) -> void:
	_hud_enabled = enabled
	visible = enabled
	if not enabled:
		_reset_gesture_state()
		_auto_idle_sec = 0.0


func is_hud_visually_visible() -> bool:
	return _hud_enabled and not _ui_hidden and _frame_visible


func set_ui_hidden(hidden: bool) -> void:
	_ui_hidden = hidden
	if _ui_content != null:
		_ui_content.visible = (not _ui_hidden) and _frame_visible


func toggle_ui_hidden() -> void:
	set_ui_hidden(not _ui_hidden)


func is_ui_hidden() -> bool:
	return _ui_hidden


func reset_gesture_state() -> void:
	_reset_gesture_state()


func _reset_gesture_state() -> void:
	_active_touches.clear()
	_gesture_consumed = false
	_mouse_pressed = false
	_mouse_drag_consumed = false
	for aid in _quick_textures:
		var info: Dictionary = _quick_textures[aid]
		if bool(info.get("hovered", false)) or bool(info.get("pressed", false)):
			info["hovered"] = false
			info["pressed"] = false
			_refresh_tex_btn_visual(str(aid))


func _on_quick_btn_gui_input(event: InputEvent, action_id: String) -> void:
	if _quick_buttons.has(action_id) and (_quick_buttons[action_id] as BaseButton).disabled:
		if event is InputEventMouseButton or event is InputEventScreenTouch:
			get_viewport().set_input_as_handled()
		return
	var triggered := false
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.button_index == MOUSE_BUTTON_LEFT:
			get_viewport().set_input_as_handled()
			if mb.pressed:
				triggered = true
	elif event is InputEventScreenTouch:
		var st: InputEventScreenTouch = event
		get_viewport().set_input_as_handled()
		if st.pressed:
			triggered = true
	if triggered:
		if action_id == "menu":
			open_menu_requested.emit()
		elif action_id == "log":
			open_log_requested.emit()
		elif action_id == "hide":
			toggle_ui_hidden()
		else:
			quick_action_requested.emit(action_id)


func _on_click_catcher_gui_input(event: InputEvent) -> void:
	if not _hud_enabled:
		return

	# 1. 移动端多点触控状态机
	if event is InputEventScreenTouch:
		var st: InputEventScreenTouch = event
		if st.pressed:
			_active_touches[st.index] = {"start": st.position, "cur": st.position}
			if _active_touches.size() >= 2 and not _gesture_consumed:
				_gesture_consumed = true
				toggle_ui_hidden()
			elif _active_touches.size() == 1 and not _gesture_consumed and not _ui_hidden and _is_skip_or_auto_active():
				# 坑 11：Skip/Auto 激活态下单指按下瞬间立即停快进/自动并消费本轮手势，防抖动或抬起误翻一句
				_gesture_consumed = true
				stop_skip_auto_requested.emit()
		else:
			var had_touch := _active_touches.has(st.index)
			_active_touches.erase(st.index)
			if _active_touches.is_empty():
				var was_consumed := _gesture_consumed
				_gesture_consumed = false
				if had_touch and not was_consumed:
					_handle_single_tap_action()
		get_viewport().set_input_as_handled()
		return

	if event is InputEventScreenDrag:
		var sd: InputEventScreenDrag = event
		if _active_touches.has(sd.index):
			var rec: Dictionary = _active_touches[sd.index]
			rec["cur"] = sd.position
			_active_touches[sd.index] = rec
			if _active_touches.size() == 1 and not _gesture_consumed:
				var start_p: Vector2 = rec["start"]
				if start_p.y - sd.position.y > SWIPE_UP_THRESHOLD:
					# 上滑拉起履历弹窗会立刻遮挡 ClickCatcher 并吞掉抬起事件，必须即时清零触控状态防幽灵触点残留
					_reset_gesture_state()
					open_log_requested.emit()
		get_viewport().set_input_as_handled()
		return

	# 2. PC 端鼠标 1:1 联调与自动化坐标点击支持（严格拦截 iOS 触控模拟鼠标事件防双触发）
	if event is InputEventMouseButton:
		var mb: InputEventMouseButton = event
		if mb.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if mb.button_index == MOUSE_BUTTON_RIGHT and mb.pressed:
			if _ui_hidden:
				set_ui_hidden(false)
			else:
				open_menu_requested.emit()
			get_viewport().set_input_as_handled()
			return
		if mb.button_index == MOUSE_BUTTON_LEFT:
			if mb.pressed:
				_mouse_pressed = true
				_mouse_start_pos = mb.position
				_mouse_drag_consumed = false
				if not _ui_hidden and _is_skip_or_auto_active():
					_mouse_drag_consumed = true
					stop_skip_auto_requested.emit()
			else:
				var was_pressed := _mouse_pressed
				var was_drag := _mouse_drag_consumed
				_mouse_pressed = false
				_mouse_drag_consumed = false
				if was_pressed and not was_drag and not _gesture_consumed:
					_handle_single_tap_action()
			get_viewport().set_input_as_handled()
			return

	if event is InputEventMouseMotion:
		var mm: InputEventMouseMotion = event
		if mm.device == InputEvent.DEVICE_ID_EMULATION:
			get_viewport().set_input_as_handled()
			return
		if _mouse_pressed and not _mouse_drag_consumed:
			if _mouse_start_pos.y - mm.position.y > SWIPE_UP_THRESHOLD:
				_reset_gesture_state()
				open_log_requested.emit()
				get_viewport().set_input_as_handled()


func _handle_single_tap_action() -> void:
	# 隐藏态轻点 -> 仅恢复 UI 不翻页
	if _ui_hidden:
		set_ui_hidden(false)
		return
	# Skip/Auto 激活态下单指轻点 -> 仅停止 Skip/Auto 绝不顺手翻页
	if _is_skip_or_auto_active():
		stop_skip_auto_requested.emit()
		return
	# 打字机二段点击铁律
	handle_primary_tap()


func _is_skip_or_auto_active() -> bool:
	if _runtime == null or not _runtime.has_method("get_vm_state"):
		return false
	var st: Dictionary = _runtime.call("get_vm_state")
	return bool(st.get("skip_mode", false)) or bool(st.get("auto_mode", false))


## 打字机二段点击铁律：
## - 若停在行内 wait_click，继续后续打字；
## - 若尚未播完，瞬间拉满全句（绝不触发 advance_requested）；
## - 若已完全播完，才发出 advance_requested 推进 VM。
func handle_primary_tap() -> void:
	if _waiting_inline_click:
		_waiting_inline_click = false
		_pause_remaining_sec = 0.0
		return
	if not is_typing_complete():
		complete_typing_instantly()
		return
	advance_requested.emit()


func trigger_primary_tap_from_shortcut() -> void:
	if not _hud_enabled:
		return
	_handle_single_tap_action()


func is_waiting_inline_click() -> bool:
	return _waiting_inline_click


func resume_inline_click() -> void:
	if _waiting_inline_click:
		_waiting_inline_click = false
		_pause_remaining_sec = 0.0


func is_typing_complete() -> bool:
	return _visible_chars_int >= _total_visible_chars and not _waiting_inline_click


func complete_typing_instantly() -> void:
	_visible_chars_float = float(_total_visible_chars)
	_visible_chars_int = _total_visible_chars
	_pause_remaining_sec = 0.0
	_waiting_inline_click = false
	for p in _pause_points:
		p["triggered"] = true
	for w in _wait_points:
		w["consumed"] = true
	var active_rich := _get_active_rich()
	if active_rich != null:
		active_rich.visible_characters = _total_visible_chars
	_update_ruby_visibility()


## 仅同步窗口模式（避免非对白 Delta 切换 meswnd02 / meswnd_h 时漏掉隐藏 click.hg3 或切换 sys_hmwnd）。
func sync_window_mode_from_delta(delta_dict: Dictionary) -> void:
	var new_novel := bool(delta_dict.get("novel_mode", _novel_mode))
	_window_mode = str(delta_dict.get("window_mode", "novel" if new_novel else _window_mode)).strip_edges().to_lower()
	_is_meswnd02 = bool(delta_dict.get("is_meswnd02", (not new_novel) and (_window_mode == "meswnd02")))
	_is_hmwnd = bool(delta_dict.get("is_hmwnd", (not new_novel) and (_window_mode == "meswnd_h")))
	if _has_hmwnd:
		var target_skin := "sys_hmwnd" if _is_hmwnd else "sys_mwnd"
		if target_skin != _active_mwnd_skin:
			_apply_mwnd_skin(target_skin)
	if _is_meswnd02 and _wait_icon != null:
		_wait_icon.visible = false


## 从 Cs2Runtime 下发的 Delta 渲染对白、说话人、富文本 spans、Ruby 注音与 NVL 模式。
func apply_dialogue_delta(delta_dict: Dictionary) -> void:
	var new_novel := bool(delta_dict.get("novel_mode", false))
	var new_frame_vis := bool(delta_dict.get("frame_visible", true))
	var speaker := str(delta_dict.get("speaker", "")).strip_edges()
	var spans: Array = delta_dict.get("richtext_spans", [])
	var plain := str(delta_dict.get("plain_text", ""))

	var mode_switched := (new_novel != _novel_mode)
	_novel_mode = new_novel
	_window_mode = str(delta_dict.get("window_mode", "novel" if new_novel else "meswnd")).strip_edges().to_lower()
	_is_meswnd02 = bool(delta_dict.get("is_meswnd02", (not new_novel) and (_window_mode == "meswnd02")))
	_is_hmwnd = bool(delta_dict.get("is_hmwnd", (not new_novel) and (_window_mode == "meswnd_h")))
	if _has_hmwnd:
		var target_skin := "sys_hmwnd" if _is_hmwnd else "sys_mwnd"
		if target_skin != _active_mwnd_skin:
			_apply_mwnd_skin(target_skin)
	if _is_meswnd02 and _wait_icon != null:
		_wait_icon.visible = false
	_frame_visible = new_frame_vis
	if _ui_content != null:
		_ui_content.visible = (not _ui_hidden) and _frame_visible

	_adv_box.visible = not _novel_mode
	_nvl_box.visible = _novel_mode
	if _quick_buttons.has("voice"):
		(_quick_buttons["voice"] as CanvasItem).visible = not _novel_mode
	if _quick_buttons.has("save"):
		var save_btn := _quick_buttons["save"] as BaseButton
		var hide_on_dis := _quick_textures.has("save") and bool(_quick_textures["save"].get("hide_when_disabled", false))
		var save_blocked := _is_runtime_save_blocked()
		save_btn.visible = _has_save_quick_btn and (not _novel_mode) and (not (save_btn.disabled and (save_blocked or hide_on_dis)))
	if _quick_buttons.has("hide"):
		(_quick_buttons["hide"] as CanvasItem).visible = not _novel_mode
	if mode_switched:
		_last_nvl_plain = ""
		_hide_all_ruby_labels()

	if speaker.is_empty():
		_speaker_label.text = ""
		_speaker_label.visible = false
	else:
		_speaker_label.text = "【%s】" % speaker
		_speaker_label.visible = true

	# 解析强类型 TextSpan（No Double State，严禁 GDScript 正则解析原始脚本）
	var base_font_sz := _active_nvl_font_size if _novel_mode else _active_adv_font_size
	var built := _build_bbcode_from_spans(spans, base_font_sz)
	var bbcode: String = str(built["bbcode"])
	var vis_total: int = int(built["visible_count"])
	_pause_points = built["pauses"]
	_wait_points = built["waits"]
	_ruby_entries = built["rubies"]
	_plain_text = plain
	_total_visible_chars = vis_total

	var active_rich := _get_active_rich()
	active_rich.text = bbcode

	# NVL 模式增量追加 vs 清页判定
	var start_chars := 0
	if _novel_mode:
		if not _last_nvl_plain.is_empty() and plain.begins_with(_last_nvl_plain) and plain.length() > _last_nvl_plain.length():
			start_chars = _count_visible_chars(_last_nvl_plain)
		else:
			start_chars = 0
		_last_nvl_plain = plain
	else:
		_last_nvl_plain = ""

	# 标记已位于 start_chars 之前的停顿点
	for p in _pause_points:
		if int(p["char_idx"]) <= start_chars:
			p["triggered"] = true
	for w in _wait_points:
		if int(w["char_idx"]) <= start_chars:
			w["consumed"] = true

	var prefs := _get_prefs()
	var cps := int(prefs.get("text_speed_cps", 45))
	var vm_state: Dictionary = _runtime.call("get_vm_state") if _runtime != null and _runtime.has_method("get_vm_state") else {}
	var is_skip := bool(vm_state.get("skip_mode", false))

	_pause_remaining_sec = 0.0
	_waiting_inline_click = false
	_auto_idle_sec = 0.0

	if is_skip or vis_total == 0:
		for p in _pause_points:
			p["triggered"] = true
		for w in _wait_points:
			w["consumed"] = true
		_visible_chars_float = float(vis_total)
		_visible_chars_int = vis_total
		active_rich.visible_characters = _visible_chars_int
	elif cps <= 0:
		if not _advance_instant_to_next_wait():
			for p in _pause_points:
				p["triggered"] = true
			_visible_chars_float = float(vis_total)
			_visible_chars_int = vis_total
			active_rich.visible_characters = _visible_chars_int
	else:
		_visible_chars_float = float(start_chars)
		_visible_chars_int = start_chars
		active_rich.visible_characters = _visible_chars_int
	_ruby_layout_dirty = true
	_refresh_dialog_opacity()
	sync_mode_buttons()
	call_deferred("_layout_ruby_labels")


func _build_bbcode_from_spans(spans: Array, base_font_sz: int) -> Dictionary:
	var bb := ""
	var vis_cnt := 0
	var pauses: Array[Dictionary] = []
	var waits: Array[Dictionary] = []
	var rubies: Array[Dictionary] = []
	var cur_align := "left"

	for raw in spans:
		if not (raw is Dictionary):
			continue
		var sp: Dictionary = raw
		var kind := str(sp.get("kind", ""))
		match kind:
			"text":
				var t := str(sp.get("text", ""))
				if t.is_empty():
					continue
				var align := str(sp.get("align", "left"))
				if align != cur_align:
					if cur_align == "center":
						bb += "[/center]"
					elif cur_align == "right":
						bb += "[/right]"
					if align == "center":
						bb += "[center]"
					elif align == "right":
						bb += "[right]"
					cur_align = align
				bb += _wrap_styled_bbcode(_escape_bbcode(t), sp, base_font_sz)
				vis_cnt += _count_visible_chars(t)
			"ruby":
				var base := str(sp.get("base", ""))
				var ruby := str(sp.get("ruby", ""))
				var start_idx := vis_cnt
				var base_len := _count_visible_chars(base)
				bb += _wrap_styled_bbcode(_escape_bbcode(base), sp, base_font_sz)
				vis_cnt += base_len
				var col_hex := ""
				if sp.has("color_rgb"):
					col_hex = "#%06x" % (int(sp["color_rgb"]) & 0xFFFFFF)
				rubies.append({
					"base_start": start_idx,
					"base_end": start_idx + base_len,
					"base_text": base,
					"ruby_text": ruby,
					"color_hex": col_hex,
				})
			"newline":
				bb += "\n"
			"pause":
				var ms := int(sp.get("ms", 0))
				if ms > 0:
					pauses.append({"char_idx": vis_cnt, "pause_ms": ms, "triggered": false})
			"wait_click":
				waits.append({"char_idx": vis_cnt, "consumed": false})
			"clear_page":
				bb = ""
				vis_cnt = 0
				pauses.clear()
				waits.clear()
				rubies.clear()

	if cur_align == "center":
		bb += "[/center]"
	elif cur_align == "right":
		bb += "[/right]"

	return {
		"bbcode": bb,
		"visible_count": vis_cnt,
		"pauses": pauses,
		"waits": waits,
		"rubies": rubies,
	}


func _wrap_styled_bbcode(escaped: String, sp: Dictionary, base_font_sz: int) -> String:
	var out := escaped
	var delta_sz := int(sp.get("font_size_delta", 0))
	if delta_sz != 0:
		var target_sz := clampi(base_font_sz + delta_sz, 12, 42)
		out = "[font_size=%d]%s[/font_size]" % [target_sz, out]
	if sp.has("color_rgb"):
		var rgb := int(sp["color_rgb"]) & 0xFFFFFF
		out = "[color=#%06x]%s[/color]" % [rgb, out]
	return out


func _escape_bbcode(s: String) -> String:
	return s.replace("[", "[lb]")


## Godot RichTextLabel 的 visible_characters 不计入换行符 `\n`，此处严格对齐可见字符计数。
func _count_visible_chars(s: String) -> int:
	var cnt := 0
	for i in range(s.length()):
		var ch := s[i]
		if ch != "\n" and ch != "\r":
			cnt += 1
	return cnt


func _get_active_rich() -> RichTextLabel:
	return _nvl_rich if _novel_mode else _adv_rich


func _get_active_ruby_pool() -> Array[Label]:
	return _nvl_ruby_pool if _novel_mode else _adv_ruby_pool


func _hide_all_ruby_labels() -> void:
	for l in _adv_ruby_pool:
		l.visible = false
	for l in _nvl_ruby_pool:
		l.visible = false


## 基于 RichTextLabel 真实换行结果定位每个 Ruby 注音 Label（兼容自动换行边界与多行对齐）。
func _layout_ruby_labels() -> void:
	_ruby_layout_dirty = false
	_hide_all_ruby_labels()
	if _ruby_entries.is_empty() or _font == null:
		return

	var rich := _get_active_rich()
	var pool := _get_active_ruby_pool()
	var font_sz := _active_nvl_font_size if _novel_mode else _active_adv_font_size
	var parsed := rich.get_parsed_text()
	var total_parsed := parsed.length()
	if total_parsed == 0:
		return

	# 临时展开全部字符并触发同步排版，避免 visible_characters==0 时 get_character_line() 返回 -1
	var saved_vis := rich.visible_characters
	rich.visible_characters = -1
	var _line_cnt := rich.get_line_count()

	# 建立“可见字符索引 -> parsed_text 原始索引”映射，精准匹配 RichTextLabel.get_character_line()
	var vis_to_raw: PackedInt32Array = PackedInt32Array()
	for idx in range(total_parsed):
		var c := parsed[idx]
		if c != "\n" and c != "\r":
			vis_to_raw.append(idx)

	var max_w := maxf(rich.size.x, 120.0)
	var sep_px := float(_active_nvl_line_sep if _novel_mode else _active_adv_line_sep)
	var line_step := _font.get_height(font_sz) + sep_px

	# 若首帧尚未完成原生排版（get_character_line 仍返回 -1），使用同字体等宽/变宽精确贪心断行兜底
	var use_native := (_line_cnt > 0 and not vis_to_raw.is_empty() and rich.get_character_line(vis_to_raw[0]) >= 0)
	var fallback_lines: Array[int] = []
	var fallback_xs: Array[float] = []
	if not use_native:
		var cur_l := 0
		var cur_x := 0.0
		for idx in range(total_parsed):
			var ch := parsed[idx]
			if ch == "\n":
				fallback_lines.append(cur_l)
				fallback_xs.append(cur_x)
				cur_l += 1
				cur_x = 0.0
			elif ch == "\r":
				fallback_lines.append(cur_l)
				fallback_xs.append(cur_x)
			else:
				var cw := _font.get_string_size(ch, HORIZONTAL_ALIGNMENT_LEFT, -1, font_sz).x
				if cur_x > 0.0 and cur_x + cw > max_w:
					cur_l += 1
					cur_x = 0.0
				fallback_lines.append(cur_l)
				fallback_xs.append(cur_x)
				cur_x += cw

	for i in range(mini(_ruby_entries.size(), pool.size())):
		var entry: Dictionary = _ruby_entries[i]
		var lbl: Label = pool[i]
		var b_start := int(entry["base_start"])
		var b_end := int(entry["base_end"])
		var ruby_txt := str(entry["ruby_text"])
		if b_start < 0 or b_start >= vis_to_raw.size() or ruby_txt.is_empty():
			continue

		var raw_start := vis_to_raw[b_start]
		var raw_end := vis_to_raw[mini(maxi(b_end - 1, b_start), vis_to_raw.size() - 1)]
		var line_idx := 0
		var end_line_idx := 0
		var prefix_w := 0.0
		var base_w := float(font_sz)
		var line_y := 0.0

		if use_native:
			line_idx = rich.get_character_line(raw_start)
			end_line_idx = rich.get_character_line(raw_end)
			var line_raw_start := raw_start
			while line_raw_start > 0 and rich.get_character_line(line_raw_start - 1) == line_idx:
				line_raw_start -= 1
			var base_line_raw_end := raw_end
			while base_line_raw_end > raw_start and rich.get_character_line(base_line_raw_end) != line_idx:
				base_line_raw_end -= 1
			var prefix_str := parsed.substr(line_raw_start, raw_start - line_raw_start).replace("\n", "")
			var base_seg_str := parsed.substr(raw_start, base_line_raw_end - raw_start + 1).replace("\n", "")
			prefix_w = _font.get_string_size(prefix_str, HORIZONTAL_ALIGNMENT_LEFT, -1, font_sz).x
			base_w = maxf(_font.get_string_size(base_seg_str, HORIZONTAL_ALIGNMENT_LEFT, -1, font_sz).x, float(font_sz) * 0.6)
			line_y = rich.get_line_offset(line_idx)
		else:
			line_idx = fallback_lines[raw_start]
			end_line_idx = fallback_lines[raw_end]
			prefix_w = fallback_xs[raw_start]
			var base_line_raw_end := raw_end
			while base_line_raw_end > raw_start and fallback_lines[base_line_raw_end] != line_idx:
				base_line_raw_end -= 1
			var base_seg_str := parsed.substr(raw_start, base_line_raw_end - raw_start + 1).replace("\n", "")
			base_w = maxf(_font.get_string_size(base_seg_str, HORIZONTAL_ALIGNMENT_LEFT, -1, font_sz).x, float(font_sz) * 0.6)
			line_y = float(line_idx) * line_step

		var ruby_sz := _font.get_string_size(ruby_txt, HORIZONTAL_ALIGNMENT_LEFT, -1, _active_ruby_font_size)
		var label_w := maxf(ruby_sz.x + 4.0, base_w)
		var center_x := prefix_w + base_w * 0.5
		var pos_x := clampf(center_x - label_w * 0.5, 0.0, maxf(max_w - label_w, 0.0))
		var pos_y := line_y - float(_active_ruby_font_size) - 2.0

		lbl.text = ruby_txt
		lbl.position = Vector2(pos_x, pos_y)
		lbl.size = Vector2(label_w, float(_active_ruby_font_size) + 4.0)
		var col_hex := str(entry.get("color_hex", ""))
		if not col_hex.is_empty():
			lbl.add_theme_color_override("font_color", Color(col_hex))
		else:
			lbl.add_theme_color_override("font_color", Color(1.0, 0.96, 0.84, 1.0))

		entry["placed_rect"] = Rect2(lbl.position, lbl.size)
		entry["placed_line"] = line_idx
		entry["wrapped_across_lines"] = (line_idx != end_line_idx)
		_ruby_entries[i] = entry

	rich.visible_characters = saved_vis
	_update_ruby_visibility()


func _update_ruby_visibility() -> void:
	var pool := _get_active_ruby_pool()
	for i in range(pool.size()):
		if i < _ruby_entries.size():
			var b_start := int(_ruby_entries[i]["base_start"])
			pool[i].visible = (_visible_chars_int >= b_start + 1)
		else:
			pool[i].visible = false


func _process(delta: float) -> void:
	if not _hud_enabled:
		return
	_step_fw_mask_sync()
	if _ruby_layout_dirty:
		_layout_ruby_labels()

	# 打字机逐字推进
	if not is_typing_complete():
		if _waiting_inline_click:
			_update_wait_icon(delta, true)
			return
		if _pause_remaining_sec > 0.0:
			_pause_remaining_sec = maxf(_pause_remaining_sec - delta, 0.0)
			_update_wait_icon(delta, false)
			return

		var prefs := _get_prefs()
		var raw_cps := float(prefs.get("text_speed_cps", 45))
		if raw_cps <= 0.0:
			# 瞬间显示模式仍须尊重行内 \@ (wait_click) 停顿，避免瞬间模式/Auto 下瞬跳越过 \@
			if _advance_instant_to_next_wait():
				_update_wait_icon(delta, true)
			else:
				complete_typing_instantly()
				_update_wait_icon(delta, not _novel_mode and _total_visible_chars > 0)
			return
		var cps := maxf(raw_cps, 1.0)
		var next_f := minf(_visible_chars_float + cps * delta, float(_total_visible_chars))
		var next_i := int(floor(next_f))

		# 按 char_idx 先后顺序检查行内 wait_click 与 pause 断点（防止大帧间隔下后置 \@ 跳过前置 \w）
		var hit_wait: Dictionary = {}
		var hit_wait_idx := 2147483647
		for w in _wait_points:
			if not bool(w["consumed"]) and next_i >= int(w["char_idx"]):
				if int(w["char_idx"]) < hit_wait_idx:
					hit_wait_idx = int(w["char_idx"])
					hit_wait = w
		var hit_pause: Dictionary = {}
		var hit_pause_idx := 2147483647
		for p in _pause_points:
			if not bool(p["triggered"]) and next_i >= int(p["char_idx"]):
				if int(p["char_idx"]) < hit_pause_idx:
					hit_pause_idx = int(p["char_idx"])
					hit_pause = p

		if not hit_pause.is_empty() and hit_pause_idx < hit_wait_idx:
			hit_pause["triggered"] = true
			next_i = hit_pause_idx
			next_f = float(next_i)
			_pause_remaining_sec = float(hit_pause["pause_ms"]) / 1000.0
		elif not hit_wait.is_empty():
			hit_wait["consumed"] = true
			next_i = hit_wait_idx
			next_f = float(next_i)
			_waiting_inline_click = true

		_visible_chars_float = next_f
		if next_i != _visible_chars_int:
			_visible_chars_int = next_i
			var active_rich := _get_active_rich()
			if active_rich != null:
				active_rich.visible_characters = _visible_chars_int
			_update_ruby_visibility()
		_update_wait_icon(delta, false)
	else:
		_update_wait_icon(delta, not _novel_mode and _total_visible_chars > 0)


func _advance_instant_to_next_wait() -> bool:
	var best_w: Dictionary = {}
	var best_idx := 2147483647
	for w in _wait_points:
		if not bool(w["consumed"]) and int(w["char_idx"]) < best_idx:
			best_idx = int(w["char_idx"])
			best_w = w
	if best_w.is_empty():
		return false
	best_w["consumed"] = true
	for p in _pause_points:
		if int(p["char_idx"]) <= best_idx:
			p["triggered"] = true
	_visible_chars_int = clampi(best_idx, 0, _total_visible_chars)
	_visible_chars_float = float(_visible_chars_int)
	_pause_remaining_sec = 0.0
	_waiting_inline_click = true
	var active_rich := _get_active_rich()
	if active_rich != null:
		active_rich.visible_characters = _visible_chars_int
	_update_ruby_visibility()
	return true


func _is_runtime_save_blocked() -> bool:
	if _runtime == null:
		return false
	var st: Dictionary = _runtime.call("get_vm_state") if _runtime.has_method("get_vm_state") else {}
	var is_rec := bool(st.get("recollection_mode", false))
	var is_dave := _runtime.has_method("is_dave_sandbox_mode") and bool(_runtime.call("is_dave_sandbox_mode"))
	return is_rec or is_dave or (_runtime.has_method("is_save_blocked") and bool(_runtime.call("is_save_blocked")))


func _update_wait_icon(delta: float, show_icon: bool) -> void:
	if _wait_icon == null:
		return
	if not show_icon or _is_meswnd02 or _window_mode == "meswnd02":
		_wait_icon.visible = false
		return
	if not _wait_icon.visible:
		_wait_icon.visible = true
		_wait_icon_frame_idx = 0
		_wait_icon_frame_timer = 0.0
		if not _wait_icon_frames.is_empty():
			_wait_icon.texture = _wait_icon_frames[0]
			_wait_icon.modulate.a = 1.0
	if _wait_icon_frames.size() > 1:
		_wait_icon_frame_timer += delta
		if _wait_icon_frame_timer >= WAIT_ICON_FRAME_SEC:
			_wait_icon_frame_timer = fmod(_wait_icon_frame_timer, WAIT_ICON_FRAME_SEC)
			_wait_icon_frame_idx = (_wait_icon_frame_idx + 1) % _wait_icon_frames.size()
			_wait_icon.texture = _wait_icon_frames[_wait_icon_frame_idx]
		_wait_icon.modulate.a = 1.0
	else:
		_wait_blink_phase += delta * 4.2
		_wait_icon.modulate.a = 0.45 + 0.55 * absf(sin(_wait_blink_phase))


func _get_prefs() -> Dictionary:
	if _runtime != null and _runtime.has_method("get_preferences"):
		return _runtime.call("get_preferences")
	return {"text_speed_cps": 45, "dialog_opacity": 0.9, "auto_wait_ms": 1800}


func _refresh_dialog_opacity() -> void:
	var prefs := _get_prefs()
	var op := clampf(float(prefs.get("dialog_opacity", 0.9)), 0.1, 1.0)
	if _adv_bg_panel != null:
		_adv_bg_panel.modulate.a = op
	if _adv_frame_tex_0 != null:
		_adv_frame_tex_0.modulate.a = op
	if _adv_frame_tex_1 != null:
		_adv_frame_tex_1.modulate.a = op


func apply_preferences() -> void:
	_refresh_dialog_opacity()


func sync_mode_buttons() -> void:
	if _runtime == null or not _runtime.has_method("get_vm_state"):
		return
	var st: Dictionary = _runtime.call("get_vm_state")
	var is_skip := bool(st.get("skip_mode", false))
	var is_auto := bool(st.get("auto_mode", false))
	var is_rec := bool(st.get("recollection_mode", false))
	var is_dave := _runtime.has_method("is_dave_sandbox_mode") and bool(_runtime.call("is_dave_sandbox_mode"))
	var is_save_blocked := is_rec or is_dave or (_runtime.has_method("is_save_blocked") and bool(_runtime.call("is_save_blocked")))
	var has_voice := not str(st.get("last_voice_name", "")).strip_edges().is_empty()
	_set_tex_btn_active("skip", is_skip)
	_set_tex_btn_active("auto", is_auto)
	# 回想 / 戴夫沙箱前端硬锁：禁用 Q.Save / Q.Load 与第 9 键 Save；
	# 第 9 键禁用态原盘为全透明占位（entry 308），在存档锁定或 Skip/Auto 禁用时直接隐藏并禁点。
	if _quick_buttons.has("qsave"):
		(_quick_buttons["qsave"] as BaseButton).disabled = is_save_blocked
		_refresh_tex_btn_visual("qsave")
	if _quick_buttons.has("qload"):
		(_quick_buttons["qload"] as BaseButton).disabled = is_save_blocked
		_refresh_tex_btn_visual("qload")
	if _quick_buttons.has("save"):
		var save_btn := _quick_buttons["save"] as BaseButton
		var save_disabled := is_save_blocked or is_skip or is_auto
		save_btn.disabled = save_disabled
		var hide_on_dis := _quick_textures.has("save") and bool(_quick_textures["save"].get("hide_when_disabled", false))
		if save_disabled and (is_save_blocked or hide_on_dis):
			if _quick_textures.has("save"):
				_quick_textures["save"]["hovered"] = false
				_quick_textures["save"]["pressed"] = false
			save_btn.visible = false
			if _quick_visuals.has("save"):
				var svtex := _quick_visuals["save"] as TextureRect
				if svtex != null:
					svtex.visible = false
					svtex.texture = null
		else:
			save_btn.visible = _has_save_quick_btn and not _novel_mode
			_refresh_tex_btn_visual("save")
	if _quick_buttons.has("voice"):
		(_quick_buttons["voice"] as BaseButton).disabled = not has_voice
		_refresh_tex_btn_visual("voice")
	if _mode_badge != null:
		if is_skip:
			_mode_badge.text = ">> SKIP"
			_mode_badge.visible = true
		elif is_auto:
			_mode_badge.text = "● AUTO"
			_mode_badge.visible = true
		elif is_dave:
			_mode_badge.text = "◈ 戴夫模式"
			_mode_badge.visible = true
		elif is_rec:
			_mode_badge.text = "◈ 回想模式"
			_mode_badge.visible = true
		else:
			_mode_badge.visible = false


func _set_tex_btn_active(action_id: String, active: bool) -> void:
	if not _quick_textures.has(action_id):
		return
	_quick_textures[action_id]["active"] = active
	_refresh_tex_btn_visual(action_id)


## 供自动化验收脚本查询真实屏幕坐标（校验 6 键点击防穿透与布局无越界，兼容 TextureButton 与 Button）。
func get_quick_button_global_rect(action_id: String) -> Rect2:
	if _quick_buttons.has(action_id):
		var btn: BaseButton = _quick_buttons[action_id]
		return btn.get_global_rect()
	return Rect2()


func get_ruby_debug_info() -> Array[Dictionary]:
	if _ruby_layout_dirty:
		_layout_ruby_labels()
	var out: Array[Dictionary] = []
	var pool := _get_active_ruby_pool()
	for i in range(mini(_ruby_entries.size(), pool.size())):
		var e: Dictionary = _ruby_entries[i]
		var lbl: Label = pool[i]
		out.append({
			"base": e.get("base_text", ""),
			"ruby": e.get("ruby_text", ""),
			"visible": lbl.visible,
			"rect": Rect2(lbl.position, lbl.size),
			"line": e.get("placed_line", -1),
			"wrapped": e.get("wrapped_across_lines", false),
		})
	return out


func get_typewriter_state() -> Dictionary:
	var save_btn := _quick_buttons.get("save", null) as BaseButton
	var voice_btn := _quick_buttons.get("voice", null) as BaseButton
	return {
		"plain_text": _plain_text,
		"visible_chars": _visible_chars_int,
		"total_chars": _total_visible_chars,
		"complete": is_typing_complete(),
		"waiting_inline_click": _waiting_inline_click,
		"novel_mode": _novel_mode,
		"window_mode": _window_mode,
		"is_meswnd02": _is_meswnd02,
		"is_hmwnd": _is_hmwnd,
		"has_hmwnd": _has_hmwnd,
		"active_mwnd_skin": _active_mwnd_skin,
		"has_save_quick_btn": _has_save_quick_btn,
		"save_btn_visible": save_btn != null and save_btn.visible,
		"save_btn_disabled": save_btn != null and save_btn.disabled,
		"voice_btn_disabled": voice_btn != null and voice_btn.disabled,
		"is_720p_layout": _is_720p_layout,
		"fw_y_bias": _fw_y_bias,
		"wait_icon_visible": _wait_icon != null and _wait_icon.visible,
		"wait_icon_frame_count": _wait_icon_frames.size(),
		"wait_icon_frame_idx": _wait_icon_frame_idx,
		"ui_hidden": _ui_hidden,
		"frame_visible": _frame_visible,
		"active_touches": _active_touches.size(),
		"gesture_consumed": _gesture_consumed,
	}


# ==============================================================================
# 对话框左侧头像 `fw` 槽位渲染与 Alpha 遮罩（从 StageLayer 迁移至 HudLayer AdvBox）
# ==============================================================================

## 消费 stage_delta 中的 `fw_*` 槽位（增删/改坐标/持续动效/补间/抖动），严格 0 add_child。
func apply_fw_stage_delta(stage_delta: Dictionary) -> void:
	if _runtime == null or not bool(stage_delta.get("changed", false)):
		return
	# 持续循环动效轻量刷新路径（如 fw mcshake）：绝不杀掉正在播放的独立抖动补间，绝不重载贴图
	if bool(stage_delta.get("continuous_tick", false)):
		var cont_upserted: Array = stage_delta.get("upserted", [])
		for item in cont_upserted:
			if item is Dictionary:
				var k := str(item.get("slot_key", ""))
				if _fw_slots.has(k):
					_apply_fw_slot_continuous_transform(item)
		return

	var removed: Array = stage_delta.get("removed", [])
	for rk in removed:
		var k := str(rk)
		if _fw_slots.has(k):
			_clear_fw_slot(k)

	var upserted: Array = stage_delta.get("upserted", [])
	for item in upserted:
		if item is Dictionary:
			var k := str(item.get("slot_key", ""))
			if _fw_slots.has(k):
				_apply_fw_slot_upsert(item)

	var motions: Array = stage_delta.get("motions", [])
	var grouped_fw_motions: Dictionary = {}
	for m in motions:
		if m is Dictionary:
			var k := str(m.get("slot_key", ""))
			if not _fw_slots.has(k):
				continue
			if str(m.get("kind", "")) == "shake":
				_apply_fw_slot_shake(m)
			else:
				if not grouped_fw_motions.has(k):
					grouped_fw_motions[k] = []
				(grouped_fw_motions[k] as Array).append(m)
	for fk in grouped_fw_motions:
		_apply_fw_slot_parallel_motions(fk, grouped_fw_motions[fk])


func clear_fw_slots() -> void:
	for k in _fw_slots:
		_clear_fw_slot(k)


func _clear_fw_slot(slot_key: String) -> void:
	if not _fw_slots.has(slot_key):
		return
	var s: Dictionary = _fw_slots[slot_key]
	_kill_fw_tweens(s)
	var root: Control = s["root"]
	var sprite: TextureRect = s["sprite"]
	root.visible = false
	sprite.texture = null
	sprite.material = null
	s["active"] = false
	s["asset"] = ""
	s["meta"] = {}


func _kill_fw_tweens(s: Dictionary) -> void:
	var tw: Variant = s.get("tween", null)
	if tw is Tween and tw.is_valid():
		tw.kill()
	s["tween"] = null
	var stw: Variant = s.get("shake_tween", null)
	if stw is Tween and stw.is_valid():
		stw.kill()
	s["shake_tween"] = null
	var spivot: Control = s.get("shake_pivot", null)
	if spivot != null:
		spivot.position = Vector2.ZERO


func _apply_fw_slot_upsert(slot_dict: Dictionary) -> void:
	var slot_key := str(slot_dict.get("slot_key", ""))
	if not _fw_slots.has(slot_key):
		return
	var s: Dictionary = _fw_slots[slot_key]
	var asset := str(slot_dict.get("asset", ""))
	if asset.is_empty():
		_clear_fw_slot(slot_key)
		return
	_kill_fw_tweens(s)

	var need_reload := (str(s["asset"]) != asset) or not bool(s["active"])
	if need_reload:
		var tex_res: Dictionary = _runtime.call("acquire_slot_texture", slot_key, asset)
		if not bool(tex_res.get("ok", false)):
			return
		var tex: Texture2D = tex_res.get("texture", null)
		if tex == null:
			return
		var sprite: TextureRect = s["sprite"]
		sprite.texture = tex
		var logical_w := float(tex_res.get("logical_w", tex.get_width()))
		var logical_h := float(tex_res.get("logical_h", tex.get_height()))
		sprite.position = Vector2.ZERO
		sprite.size = Vector2(logical_w, logical_h)

		var root: Control = s["root"]
		root.size = Vector2(logical_w, logical_h)
		var base_x := int(tex_res.get("base_x", 0))
		var base_y := int(tex_res.get("base_y", 0))
		var anchor_x := float(tex_res.get("anchor_x", 0))
		var anchor_y := float(tex_res.get("anchor_y", 0))
		if base_x != 0 or base_y != 0:
			root.pivot_offset = Vector2(anchor_x, anchor_y)
		else:
			root.pivot_offset = Vector2(logical_w * 0.5, logical_h * 0.5)

		s["asset"] = asset
		s["meta"] = tex_res
		s["active"] = true

	# 按 meswnd.fes #FACEINFO / #MES_SETFACE 原厂公式计算 fpl 内局部坐标：
	# local_anchor = (fbase - fpl.pos) + (script_x, script_y + fw_y_bias)
	var root: Control = s["root"]
	var meta: Dictionary = s["meta"]
	var base_x := int(meta.get("base_x", 0))
	var base_y := int(meta.get("base_y", 0))
	var anchor_x := float(meta.get("anchor_x", 0))
	var anchor_y := float(meta.get("anchor_y", 0))
	var bbox_x := float(meta.get("bbox_x", 0))
	var bbox_y := float(meta.get("bbox_y", 0))

	var script_x := float(slot_dict.get("x", 0))
	var script_y := float(slot_dict.get("y", 0))
	var rel_fbase := _fbase_pos - _fpl_rect.position
	var face_anchor_x := rel_fbase.x + script_x
	var face_anchor_y := rel_fbase.y + script_y + _fw_y_bias
	if base_x != 0 or base_y != 0:
		root.position = Vector2(face_anchor_x - anchor_x, face_anchor_y - anchor_y)
	else:
		root.position = Vector2(face_anchor_x + bbox_x, face_anchor_y + bbox_y)

	root.scale = Vector2(float(slot_dict.get("scale_x", 1.0)), float(slot_dict.get("scale_y", 1.0)))
	root.rotation_degrees = float(slot_dict.get("rot_deg", 0.0))
	root.modulate = Color(1.0, 1.0, 1.0, clampf(float(slot_dict.get("alpha", 255)) / 255.0, 0.0, 1.0))
	root.visible = bool(slot_dict.get("visible", true))
	root.z_index = clampi(int(slot_dict.get("z_order", 600)) - 600, 0, 10)

	var cm_str := str(slot_dict.get("color_mode", "normal"))
	var cm_int := 0
	match cm_str:
		"sepia": cm_int = 1
		"mono": cm_int = 2
		"negative": cm_int = 3
	s["color_mode"] = cm_int
	s["tone_rgb"] = Vector3(
		float(slot_dict.get("tone_r", 1.0)),
		float(slot_dict.get("tone_g", 1.0)),
		float(slot_dict.get("tone_b", 1.0))
	)
	_update_fw_mask_materials(s)


func _apply_fw_slot_shake(m: Dictionary) -> void:
	var slot_key := str(m.get("slot_key", ""))
	if not _fw_slots.has(slot_key):
		return
	var s: Dictionary = _fw_slots[slot_key]
	if not bool(s["active"]):
		return
	var dur_sec := maxf(float(m.get("duration_ms", 0)) / 1000.0, 0.016)
	var spivot: Control = s["shake_pivot"]
	var stw: Variant = s.get("shake_tween", null)
	if stw is Tween and stw.is_valid():
		stw.kill()
	spivot.position = Vector2.ZERO
	var amp_x := float(m.get("amp_x", 6))
	var amp_y := float(m.get("amp_y", 6))
	var cycles := maxi(int(m.get("cycles", 3)), 1)
	var step_t := dur_sec / float(cycles * 2 + 1)
	var tw := create_tween()
	for i in range(cycles):
		var decay := 1.0 - (float(i) / float(cycles + 1)) * 0.5
		tw.tween_property(spivot, "position", Vector2(amp_x * decay, -amp_y * decay), step_t)
		tw.tween_property(spivot, "position", Vector2(-amp_x * decay, amp_y * decay), step_t)
	tw.tween_property(spivot, "position", Vector2.ZERO, step_t)
	s["shake_tween"] = tw


func _compute_fw_root_pos(script_x: float, script_y: float, meta: Dictionary) -> Vector2:
	var base_x := int(meta.get("base_x", 0))
	var base_y := int(meta.get("base_y", 0))
	var anchor_x := float(meta.get("anchor_x", 0))
	var anchor_y := float(meta.get("anchor_y", 0))
	var bbox_x := float(meta.get("bbox_x", 0))
	var bbox_y := float(meta.get("bbox_y", 0))
	var rel_fbase := _fbase_pos - _fpl_rect.position
	var face_anchor_x := rel_fbase.x + script_x
	var face_anchor_y := rel_fbase.y + script_y + _fw_y_bias
	if base_x != 0 or base_y != 0:
		return Vector2(face_anchor_x - anchor_x, face_anchor_y - anchor_y)
	return Vector2(face_anchor_x + bbox_x, face_anchor_y + bbox_y)


func _apply_fw_slot_continuous_transform(slot_dict: Dictionary) -> void:
	var slot_key := str(slot_dict.get("slot_key", ""))
	if not _fw_slots.has(slot_key):
		return
	var s: Dictionary = _fw_slots[slot_key]
	var asset := str(slot_dict.get("asset", ""))
	if asset.is_empty():
		return
	if not bool(s["active"]) or str(s["asset"]) != asset:
		_apply_fw_slot_upsert(slot_dict)
		return
	var root: Control = s["root"]
	var meta: Dictionary = s["meta"]
	root.position = _compute_fw_root_pos(float(slot_dict.get("x", 0)), float(slot_dict.get("y", 0)), meta)
	root.scale = Vector2(float(slot_dict.get("scale_x", 1.0)), float(slot_dict.get("scale_y", 1.0)))
	root.rotation_degrees = float(slot_dict.get("rot_deg", 0.0))
	root.modulate = Color(1.0, 1.0, 1.0, clampf(float(slot_dict.get("alpha", 255)) / 255.0, 0.0, 1.0))
	root.visible = bool(slot_dict.get("visible", true))
	_update_fw_mask_materials(s)


func _apply_fw_slot_parallel_motions(slot_key: String, motion_list: Array) -> void:
	if not _fw_slots.has(slot_key) or motion_list.is_empty():
		return
	var s: Dictionary = _fw_slots[slot_key]
	if not bool(s["active"]):
		return
	var root: Control = s["root"]
	var meta: Dictionary = s["meta"]
	var prev_tw: Variant = s.get("tween", null)
	if prev_tw is Tween and prev_tw.is_valid():
		prev_tw.kill()
	var tw := create_tween()
	tw.set_parallel(true)
	for raw in motion_list:
		var m: Dictionary = raw
		var dur_sec := maxf(float(m.get("duration_ms", 0)) / 1000.0, 0.016)
		var kind := str(m.get("kind", ""))
		match kind:
			"move":
				root.position = _compute_fw_root_pos(float(m.get("from_x", 0)), float(m.get("from_y", 0)), meta)
				var to_p := _compute_fw_root_pos(float(m.get("to_x", 0)), float(m.get("to_y", 0)), meta)
				var prop := tw.tween_property(root, "position", to_p, dur_sec)
				match str(m.get("ease", "linear")):
					"ease_in": prop.set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_IN)
					"ease_out": prop.set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_OUT)
					"ease_in_out": prop.set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
			"fade":
				root.modulate.a = clampf(float(m.get("from_alpha", 0)) / 255.0, 0.0, 1.0)
				tw.tween_property(root, "modulate:a", clampf(float(m.get("to_alpha", 255)) / 255.0, 0.0, 1.0), dur_sec)
			"scale":
				root.scale = Vector2(float(m.get("from_sx", 1.0)), float(m.get("from_sy", 1.0)))
				tw.tween_property(root, "scale", Vector2(float(m.get("to_sx", 1.0)), float(m.get("to_sy", 1.0))), dur_sec)
			"rot":
				root.rotation_degrees = float(m.get("from_deg", 0.0))
				tw.tween_property(root, "rotation_degrees", float(m.get("to_deg", 0.0)), dur_sec)
	s["tween"] = tw


func _update_fw_mask_materials(s: Dictionary) -> void:
	var root: Control = s["root"]
	var spivot: Control = s["shake_pivot"]
	var sc := root.scale
	var piv := root.pivot_offset
	var has_mask := 1 if _fw_mask_tex != null else 0
	var cm_int := int(s.get("color_mode", 0))
	var tone_v: Vector3 = s.get("tone_rgb", Vector3(1.0, 1.0, 1.0))

	var node: TextureRect = s["sprite"]
	var mat: ShaderMaterial = s["mat_main"]
	if mat == null:
		return
	# 精确计入 root.scale 与 root.pivot_offset，使缩放头像时采样 fpl 遮罩 UV 零偏移
	var local_tl := spivot.position + node.position
	var fpl_tl := root.position + piv + (local_tl - piv) * sc
	var fpl_sz := node.size * sc
	mat.set_shader_parameter("mask_tex", _fw_mask_tex)
	mat.set_shader_parameter("has_mask", has_mask)
	mat.set_shader_parameter("fpl_size", _fpl_rect.size)
	mat.set_shader_parameter("sprite_offset", fpl_tl)
	mat.set_shader_parameter("sprite_size", fpl_sz)
	mat.set_shader_parameter("color_mode", cm_int)
	mat.set_shader_parameter("tone_rgb", tone_v)
	node.material = mat


func _step_fw_mask_sync() -> void:
	for slot_key in _fw_slots:
		var s: Dictionary = _fw_slots[slot_key]
		if not bool(s["active"]):
			continue
		var need_mat_sync := false
		var tw: Variant = s.get("tween", null)
		if tw is Tween and tw.is_valid():
			need_mat_sync = true
		var stw: Variant = s.get("shake_tween", null)
		if stw is Tween and stw.is_valid():
			need_mat_sync = true
		if need_mat_sync:
			_update_fw_mask_materials(s)


func get_fw_debug_state(slot_key: String = "fw_0") -> Dictionary:
	if not _fw_slots.has(slot_key):
		return {}
	var s: Dictionary = _fw_slots[slot_key]
	var root: Control = s["root"]
	return {
		"active": bool(s["active"]),
		"asset": str(s["asset"]),
		"in_hud_layer": true,
		"has_mask": _fw_mask_tex != null,
		"local_pos": root.position,
		"global_rect": root.get_global_rect(),
		"visible_in_tree": root.is_visible_in_tree(),
		"fpl_global_rect": _fw_plane.get_global_rect() if _fw_plane != null else Rect2(),
		"adv_box_global_rect": _adv_box.get_global_rect() if _adv_box != null else Rect2(),
	}


func get_quick_btn_visual_debug(action_id: String) -> Dictionary:
	if not _quick_visuals.has(action_id) or not _quick_textures.has(action_id):
		return {}
	var vtex := _quick_visuals[action_id] as TextureRect
	var info: Dictionary = _quick_textures[action_id]
	var hn: Dictionary = info.get("normal", {})
	var hh: Dictionary = info.get("hover", {})
	return {
		"clip_contents": (_quick_buttons[action_id] as Control).clip_contents,
		"visual_size": vtex.size,
		"normal_size": Vector2(float(hn.get("w", 0)), float(hn.get("h", 0))),
		"hover_size": Vector2(float(hh.get("w", 0)), float(hh.get("h", 0))),
		"has_texture": vtex.texture != null,
	}


func _exit_tree() -> void:
	clear_fw_slots()
	_fw_mask_tex = null
	_wait_icon_frames.clear()
	if _wait_icon != null:
		_wait_icon.texture = null
	_mwnd_skin_cache.clear()
	for k in _quick_visuals:
		var vt := _quick_visuals[k] as TextureRect
		if vt != null:
			vt.texture = null
	_quick_visuals.clear()
	_quick_textures.clear()
