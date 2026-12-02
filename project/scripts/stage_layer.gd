extends CanvasLayer
class_name StageLayer
## 第一层舞台渲染层（CanvasLayer 0）：
## 1. 严格固定 Slot 槽位池（Bg[8]/Eg[8]/Cg[8]/Fg[8]/Pl[32]/Fw[4] 预分配），运行期 0 次 add_child；
## 2. 所有节点 mouse_filter = IGNORE，绝不吞噬触控/点击事件；
## 3. 旧画面单张静态 ImageTexture 抓拍转场（严禁常驻双 SubViewport），支持 fade/wipe/rwipe/wipe2/rwmos，
##    转场完成帧立即隐藏并将 old_tex / mask_tex 置 null 释放显存；
## 4. 承接 move/fade/scale/rot/shake 连续补间动画，严格遵循 CS2 原厂静态精准立绘差分（无伪口型/伪眨眼叠画）；
## 5. 预留 capture_stage_thumbnail() -> PackedByteArray（192x108 纯舞台缩略图 <= 15KB）供 Batch 3B 存读档使用。

const TRANSITION_SHADER_PATH := "res://shaders/stage_transition.gdshader"
const SLOT_FILTER_SHADER_PATH := "res://shaders/stage_slot_filter.gdshader"

const GROUP_SLOT_COUNTS := {
	"bg": 8,
	"eg": 8,
	"cg": 8,
	"fg": 8,
	"pl": 32,
}
const VIDEO_SLOT_POOL_SIZE := 2

var _runtime: Node = null
var _logical_size := Vector2(1024.0, 576.0)

var _stage_root: Control = null
var _backdrop: ColorRect = null
var _slot_container: Control = null
var _transition_rect: ColorRect = null
var _transition_mat: ShaderMaterial = null
var _slot_filter_shader: Shader = null

# 固定 Slot 节点池：slot_key -> {clip_wrapper, root, shake_pivot, sprite, active, asset, z_order, logical_x, logical_y, meta, tween, shake_tween, filter_mat, has_clip_rect, clip_rect, clip_origin}
var _slots: Dictionary = {}
# 固定图层视频槽位池（预建 2 个静态 VideoStreamPlayer，运行期严格 0 add_child，承接 pl video / vcom）
var _video_slots: Array[Dictionary] = []
var _desired_video_slots: Dictionary = {} # slot_key -> 最近一次处于播放态的 slot_dict（用于 Skip 结束无缝自恢复）
var _finished_oneshot_videos: Dictionary = {} # slot_key -> 已自然播毕的单次 video_asset（防后续 blend/rdraw 误重播）
var _skip_suppress_videos: bool = false
var _last_video_purge_bytes: int = 0
var _video_purge_count: int = 0
var _initial_slot_container_children: int = 0
var _initial_total_slot_nodes: int = 0
var _runtime_add_child_count: int = 0

# 转场状态（严禁常驻双 SubViewport；仅瞬态持有一张旧画面 ImageTexture，结束即置 null）
var _transition_tween: Tween = null
var _old_snapshot_tex: ImageTexture = null
var _active_transition_kind: String = ""


func _ready() -> void:
	layer = 0

	_stage_root = Control.new()
	_stage_root.name = "StageRoot"
	_stage_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_stage_root)
	_stage_root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_backdrop = ColorRect.new()
	_backdrop.name = "BlackBackdrop"
	_backdrop.color = Color(0.0, 0.0, 0.0, 1.0)
	_backdrop.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_stage_root.add_child(_backdrop)
	_backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_slot_container = Control.new()
	_slot_container.name = "FixedSlotPool"
	_slot_container.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_stage_root.add_child(_slot_container)
	_slot_container.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_slot_filter_shader = load(SLOT_FILTER_SHADER_PATH)

	# 预分配全部 64 个固定舞台槽位（Bg/Eg/Cg/Fg/Pl；Fw 头像已归位 HudLayer）+ 2 个静态图层视频槽，此后运行期严禁再 add_child！
	for group_name in ["bg", "eg", "cg", "fg", "pl"]:
		var cnt: int = int(GROUP_SLOT_COUNTS[group_name])
		for idx in range(cnt):
			var key := "%s_%d" % [group_name, idx]
			_create_fixed_slot(key)

	for vidx in range(VIDEO_SLOT_POOL_SIZE):
		_create_fixed_video_slot(vidx)

	_initial_slot_container_children = _slot_container.get_child_count()
	_initial_total_slot_nodes = _count_subtree_nodes(_slot_container)

	# 全屏转场覆盖层（固定单节点，默认隐藏）
	_transition_rect = ColorRect.new()
	_transition_rect.name = "TransitionOverlay"
	_transition_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_transition_rect.visible = false
	_transition_rect.z_index = 4000
	var tr_shader: Shader = load(TRANSITION_SHADER_PATH)
	if tr_shader != null:
		_transition_mat = ShaderMaterial.new()
		_transition_mat.shader = tr_shader
		_transition_rect.material = _transition_mat
	_stage_root.add_child(_transition_rect)
	_transition_rect.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)


func _create_fixed_slot(slot_key: String) -> void:
	# 外层静态裁剪容器（支持 half_planeL/R 与 str3_planeL/R/C 分屏 clip_rect，零 RenderTarget、0 add_child）
	var clip_wrapper := Control.new()
	clip_wrapper.name = "Clip_%s" % slot_key
	clip_wrapper.position = Vector2.ZERO
	clip_wrapper.size = _logical_size
	clip_wrapper.clip_contents = false
	clip_wrapper.mouse_filter = Control.MOUSE_FILTER_IGNORE

	var root := Control.new()
	root.name = "Slot_%s" % slot_key
	root.visible = false
	root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	clip_wrapper.add_child(root)

	# 预分配独立抖动支点，与 root.position 的 move 补间彻底解耦（运行期零 add_child）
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

	_slot_container.add_child(clip_wrapper)

	_slots[slot_key] = {
		"clip_wrapper": clip_wrapper,
		"root": root,
		"shake_pivot": shake_pivot,
		"sprite": main_tex,
		"active": false,
		"asset": "",
		"z_order": 0,
		"logical_x": 0.0,
		"logical_y": 0.0,
		"meta": {},
		"tween": null,
		"shake_tween": null,
		"filter_mat": null,
		"has_clip_rect": false,
		"clip_rect": Rect2(),
		"clip_origin": Vector2.ZERO,
	}


func _create_fixed_video_slot(pool_idx: int) -> void:
	var clip_wrapper := Control.new()
	clip_wrapper.name = "VideoClip_%d" % pool_idx
	clip_wrapper.position = Vector2.ZERO
	clip_wrapper.size = _logical_size
	clip_wrapper.clip_contents = false
	clip_wrapper.visible = false
	clip_wrapper.mouse_filter = Control.MOUSE_FILTER_IGNORE

	var vroot := Control.new()
	vroot.name = "VideoRoot_%d" % pool_idx
	vroot.position = Vector2.ZERO
	vroot.size = _logical_size
	vroot.mouse_filter = Control.MOUSE_FILTER_IGNORE
	clip_wrapper.add_child(vroot)

	var vplayer := VideoStreamPlayer.new()
	vplayer.name = "VideoPlayer_%d" % pool_idx
	vplayer.expand = true
	vplayer.position = Vector2.ZERO
	vplayer.size = _logical_size
	vplayer.volume_db = -80.0
	vplayer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	vplayer.finished.connect(_on_stage_video_finished.bind(pool_idx))
	vroot.add_child(vplayer)

	_slot_container.add_child(clip_wrapper)

	_video_slots.append({
		"pool_idx": pool_idx,
		"clip_wrapper": clip_wrapper,
		"root": vroot,
		"player": vplayer,
		"bound_slot_key": "",
		"video_asset": "",
		"ogv_path": "",
		"playing": false,
		"loop": false,
		"missing_ogv": false,
		"z_order": 0,
		"has_clip_rect": false,
		"clip_rect": Rect2(),
		"clip_origin": Vector2.ZERO,
		"last_use_seq": 0,
	})


func setup(runtime_node: Node, logical_w: int, logical_h: int) -> void:
	_runtime = runtime_node
	_logical_size = Vector2(float(maxi(logical_w, 320)), float(maxi(logical_h, 180)))
	for k in _slots:
		var s: Dictionary = _slots[k]
		if not bool(s.get("has_clip_rect", false)):
			var cw: Control = s["clip_wrapper"]
			cw.position = Vector2.ZERO
			cw.size = _logical_size
	for vs in _video_slots:
		if not bool(vs.get("has_clip_rect", false)):
			var vcw: Control = vs["clip_wrapper"]
			vcw.position = Vector2.ZERO
			vcw.size = _logical_size
		var vroot: Control = vs["root"]
		var vplayer: VideoStreamPlayer = vs["player"]
		vroot.size = _logical_size
		vplayer.size = _logical_size


## 接收 Cs2Runtime 下发的 stage_delta：按需抓拍旧画面 -> 切换固定 Slot -> 执行 Shader 转场与连续补间。
## can_grab_viewport 仅在确认 HUD / 选项 / 视频 / 弹窗 / Toast 全部不可见时由调用方传 true。
func apply_stage_delta(stage_delta: Dictionary, can_grab_viewport: bool = false) -> void:
	if _runtime == null or not bool(stage_delta.get("changed", false)):
		return

	# 持续循环动效（mcmove / mcarc / mcscalecos / pl 父子仿射）每帧轻量平铺刷新路径：
	# 绝不触发转场抓拍、绝不重新加载纹理、绝不打断独立抖动补间，0 add_child！
	if bool(stage_delta.get("continuous_tick", false)):
		var cont_upserted: Array = stage_delta.get("upserted", [])
		for item in cont_upserted:
			if item is Dictionary:
				_apply_slot_continuous_transform(item)
		return

	var trans_var: Variant = stage_delta.get("transition", null)
	var trans_kind := ""
	var trans_dur_ms := 0
	var trans_mask := ""
	if trans_var is Dictionary:
		trans_kind = str(trans_var.get("kind", "")).to_lower()
		trans_dur_ms = int(trans_var.get("duration_ms", 0))
		trans_mask = str(trans_var.get("mask_name", ""))

	var use_transition := trans_dur_ms > 0 and trans_kind != "" and trans_kind != "instant"
	var captured_old: ImageTexture = null
	if use_transition:
		# 先结束前一次未完转场并立即释放旧纹理
		finish_transition_immediately()
		var old_img := _capture_pure_stage_image(int(_logical_size.x), int(_logical_size.y), can_grab_viewport)
		if old_img != null and not old_img.is_empty():
			captured_old = ImageTexture.create_from_image(old_img)
	else:
		finish_transition_immediately()
		if trans_kind == "instant":
			# Skip / Prev / Next / Q.Load 瞬间落地时终止所有旧槽位残留补间，防止跨场景串位
			for k in _slots:
				_kill_slot_tweens(_slots[k])

	# 1. 移除离场槽位（零 queue_free，仅隐藏与置空纹理）
	var removed: Array = stage_delta.get("removed", [])
	for rk in removed:
		_clear_slot(str(rk))

	# 2. 更新新增/变更槽位（零 add_child，直接复用固定槽位）
	var upserted: Array = stage_delta.get("upserted", [])
	for item in upserted:
		if item is Dictionary:
			_apply_slot_upsert(item)

	# 3. 执行连续补间（move / fade / scale / rot / shake），同帧同槽位多条补间合并至同一并行 Tween 避免互相 kill
	var motions: Array = stage_delta.get("motions", [])
	var grouped_motions: Dictionary = {}
	for m in motions:
		if m is Dictionary:
			var sk := str(m.get("slot_key", ""))
			if str(m.get("kind", "")) == "shake":
				_apply_slot_shake(m)
			else:
				if not grouped_motions.has(sk):
					grouped_motions[sk] = []
				(grouped_motions[sk] as Array).append(m)
	for sk in grouped_motions:
		_apply_slot_parallel_motions(sk, grouped_motions[sk])

	# 4. 启动 GLES3 转场 Shader
	if use_transition and captured_old != null:
		start_shader_transition(trans_kind, trans_dur_ms, trans_mask, captured_old)


var _video_use_counter: int = 0


func _clear_sprite_slot_only(slot_key: String) -> void:
	if not _slots.has(slot_key):
		return
	var s: Dictionary = _slots[slot_key]
	_kill_slot_tweens(s)
	var cw: Control = s["clip_wrapper"]
	var root: Control = s["root"]
	var sprite: TextureRect = s["sprite"]
	cw.clip_contents = false
	cw.position = Vector2.ZERO
	cw.size = _logical_size
	cw.z_index = 0
	root.visible = false
	sprite.texture = null
	sprite.material = null
	s["active"] = false
	s["asset"] = ""
	s["meta"] = {}
	s["has_clip_rect"] = false
	s["clip_rect"] = Rect2()
	s["clip_origin"] = Vector2.ZERO


func _clear_slot(slot_key: String) -> void:
	_desired_video_slots.erase(slot_key)
	_finished_oneshot_videos.erase(slot_key)
	_release_video_slot_for_key(slot_key)
	_clear_sprite_slot_only(slot_key)


func clear_all_slots() -> void:
	finish_transition_immediately()
	stop_all_stage_videos()
	for slot_key in _slots:
		_clear_sprite_slot_only(slot_key)


func _release_video_slot(vs: Dictionary) -> void:
	var vplayer: VideoStreamPlayer = vs["player"]
	var cw: Control = vs["clip_wrapper"]
	if vplayer != null:
		vplayer.stop()
		vplayer.stream = null
		vplayer.paused = false
		vplayer.loop = false
	if cw != null:
		cw.visible = false
		cw.clip_contents = false
		cw.position = Vector2.ZERO
		cw.size = _logical_size
		cw.z_index = 0
	vs["bound_slot_key"] = ""
	vs["video_asset"] = ""
	vs["ogv_path"] = ""
	vs["playing"] = false
	vs["loop"] = false
	vs["missing_ogv"] = false
	vs["z_order"] = 0
	vs["has_clip_rect"] = false
	vs["clip_rect"] = Rect2()
	vs["clip_origin"] = Vector2.ZERO


func _release_video_slot_for_key(slot_key: String) -> void:
	for vs in _video_slots:
		if str(vs["bound_slot_key"]) == slot_key:
			_release_video_slot(vs)


func _stop_video_players_only() -> void:
	for vs in _video_slots:
		_release_video_slot(vs)


func stop_all_stage_videos() -> void:
	_desired_video_slots.clear()
	_finished_oneshot_videos.clear()
	_stop_video_players_only()


func set_skip_suppress_videos(active: bool) -> void:
	var was_suppressed := _skip_suppress_videos
	_skip_suppress_videos = active
	if active:
		# Skip 期间立即释放全部视频流 stream = null，但保留 _desired_video_slots 以便退出 Skip 时无缝自恢复
		_stop_video_players_only()
	elif was_suppressed and not _desired_video_slots.is_empty():
		var pending_keys := _desired_video_slots.keys()
		for sk in pending_keys:
			var sdict: Variant = _desired_video_slots.get(sk, null)
			if sdict is Dictionary:
				_apply_video_slot_upsert(str(sk), sdict)


func set_stage_videos_paused(paused: bool) -> void:
	for vs in _video_slots:
		if bool(vs["playing"]):
			var vplayer: VideoStreamPlayer = vs["player"]
			if vplayer != null and vplayer.stream != null:
				vplayer.paused = paused


func _on_stage_video_finished(pool_idx: int) -> void:
	if pool_idx < 0 or pool_idx >= _video_slots.size():
		return
	var vs: Dictionary = _video_slots[pool_idx]
	if not bool(vs["playing"]):
		return
	var vplayer: VideoStreamPlayer = vs["player"]
	if bool(vs["loop"]):
		if vplayer != null and vplayer.stream != null:
			vplayer.play()
	else:
		# 单次视频（vcom play 1）播毕：记录已完成资产并立即归还静态槽位与 stream = null，防止后续 blend/rdraw 误重播
		var bound_key := str(vs["bound_slot_key"])
		var v_asset := str(vs["video_asset"])
		if not bound_key.is_empty():
			if not v_asset.is_empty():
				_finished_oneshot_videos[bound_key] = v_asset
			_desired_video_slots.erase(bound_key)
		_release_video_slot(vs)


func _find_or_alloc_video_slot(slot_key: String) -> Dictionary:
	for vs in _video_slots:
		if str(vs["bound_slot_key"]) == slot_key:
			return vs
	for vs in _video_slots:
		if str(vs["bound_slot_key"]).is_empty():
			return vs
	for vs in _video_slots:
		if not bool(vs["playing"]):
			_release_video_slot(vs)
			return vs
	# 2 槽均处于播放态时回收最旧一槽并立即释放 stream = null
	var oldest: Dictionary = _video_slots[0]
	for vs in _video_slots:
		if int(vs["last_use_seq"]) < int(oldest["last_use_seq"]):
			oldest = vs
	_release_video_slot(oldest)
	return oldest


func _apply_slot_clip_rect(s: Dictionary, slot_dict: Dictionary) -> void:
	var cw: Control = s["clip_wrapper"]
	var has_clip := bool(slot_dict.get("has_clip_rect", false))
	if has_clip:
		var cx := float(slot_dict.get("clip_x", 0.0))
		var cy := float(slot_dict.get("clip_y", 0.0))
		var clip_w := maxf(float(slot_dict.get("clip_w", _logical_size.x)), 1.0)
		var clip_h := maxf(float(slot_dict.get("clip_h", _logical_size.y)), 1.0)
		cw.position = Vector2(cx, cy)
		cw.size = Vector2(clip_w, clip_h)
		cw.clip_contents = true
		s["has_clip_rect"] = true
		s["clip_rect"] = Rect2(cx, cy, clip_w, clip_h)
		s["clip_origin"] = Vector2(cx, cy)
	else:
		cw.position = Vector2.ZERO
		cw.size = _logical_size
		cw.clip_contents = false
		s["has_clip_rect"] = false
		s["clip_rect"] = Rect2()
		s["clip_origin"] = Vector2.ZERO


func _apply_video_slot_geometry(vs: Dictionary, slot_dict: Dictionary) -> void:
	_apply_slot_clip_rect(vs, slot_dict)
	var cw: Control = vs["clip_wrapper"]
	var vroot: Control = vs["root"]
	var vplayer: VideoStreamPlayer = vs["player"]
	var clip_origin: Vector2 = vs["clip_origin"]
	var lx := float(slot_dict.get("x", 0))
	var ly := float(slot_dict.get("y", 0))
	var bx := float(slot_dict.get("base_x", 0))
	var by := float(slot_dict.get("base_y", 0))
	vroot.size = _logical_size
	vplayer.size = _logical_size
	if bx != 0.0 or by != 0.0:
		vroot.pivot_offset = Vector2(bx, by)
		vroot.position = Vector2(lx - bx, ly - by) - clip_origin
	else:
		vroot.pivot_offset = _logical_size * 0.5
		vroot.position = Vector2(lx, ly) - clip_origin
	vroot.scale = Vector2(float(slot_dict.get("scale_x", 1.0)), float(slot_dict.get("scale_y", 1.0)))
	vroot.rotation_degrees = float(slot_dict.get("rot_deg", 0.0))
	vroot.modulate = Color(1.0, 1.0, 1.0, clampf(float(slot_dict.get("alpha", 255)) / 255.0, 0.0, 1.0))
	var z_ord := int(slot_dict.get("z_order", 0))
	vs["z_order"] = z_ord
	cw.z_index = clampi(z_ord, -4000, 3900)


func _apply_video_slot_upsert(slot_key: String, slot_dict: Dictionary) -> void:
	if _video_slots.is_empty():
		return
	var video_asset := str(slot_dict.get("video_asset", "")).strip_edges()
	var rust_want_play := bool(slot_dict.get("video_playing", false))
	var want_loop := bool(slot_dict.get("video_loop", false))
	var want_vis := bool(slot_dict.get("visible", true))

	# 未起播（pl video 预声明或 vcom stop）不占静态视频槽，立即释放已有绑定防误挤占其他播放槽
	if not rust_want_play:
		_desired_video_slots.erase(slot_key)
		_finished_oneshot_videos.erase(slot_key)
		_release_video_slot_for_key(slot_key)
		return

	if str(_finished_oneshot_videos.get(slot_key, "")) != video_asset:
		_finished_oneshot_videos.erase(slot_key)
	elif not want_loop:
		# 该槽位的同名单次视频已自然播毕，后续属性微调（如 bla_014 L546 `pl 0 blend 0`）严禁误重播
		_desired_video_slots.erase(slot_key)
		_release_video_slot_for_key(slot_key)
		return

	_desired_video_slots[slot_key] = slot_dict.duplicate(true)
	if _skip_suppress_videos:
		_release_video_slot_for_key(slot_key)
		return

	var vs := _find_or_alloc_video_slot(slot_key)
	_video_use_counter += 1
	vs["last_use_seq"] = _video_use_counter
	vs["bound_slot_key"] = slot_key
	_apply_video_slot_geometry(vs, slot_dict)

	var vplayer: VideoStreamPlayer = vs["player"]
	var cw: Control = vs["clip_wrapper"]

	var same_playing := (str(vs["video_asset"]) == video_asset) and bool(vs["playing"]) and (vplayer.stream != null or bool(vs["missing_ogv"]))
	if same_playing:
		vs["loop"] = want_loop
		vplayer.loop = want_loop
		cw.visible = want_vis and not bool(vs["missing_ogv"])
		return

	# 起播新图层视频：先释放旧流，再强制回收未引用纹理防 OOM
	vplayer.stop()
	vplayer.stream = null
	_last_video_purge_bytes = 0
	if _runtime != null and _runtime.has_method("purge_unused_textures"):
		_last_video_purge_bytes = int(_runtime.call("purge_unused_textures"))
		_video_purge_count += 1

	var ogv_path := ""
	if _runtime != null and _runtime.has_method("resolve_movie_ogv_path"):
		ogv_path = str(_runtime.call("resolve_movie_ogv_path", video_asset))

	vs["video_asset"] = video_asset
	vs["ogv_path"] = ogv_path
	vs["loop"] = want_loop
	vs["playing"] = true

	if ogv_path.is_empty() or not FileAccess.file_exists(ogv_path):
		vs["missing_ogv"] = true
		vplayer.stream = null
		cw.visible = false
		push_warning("[StageVideo] 未找到图层视频 .ogv，已平滑跳过: %s (slot=%s)" % [video_asset, slot_key])
		return

	var stream := VideoStreamTheora.new()
	stream.file = ogv_path
	vplayer.stream = stream
	vplayer.loop = want_loop
	vplayer.volume_db = -80.0
	vplayer.paused = false
	vs["missing_ogv"] = false
	cw.visible = want_vis
	vplayer.play()


func _kill_slot_tweens(s: Dictionary) -> void:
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


func _apply_slot_continuous_transform(slot_dict: Dictionary) -> void:
	var slot_key := str(slot_dict.get("slot_key", ""))
	var video_asset := str(slot_dict.get("video_asset", "")).strip_edges()
	if not video_asset.is_empty():
		if _desired_video_slots.has(slot_key) and bool(slot_dict.get("video_playing", false)):
			_desired_video_slots[slot_key] = slot_dict.duplicate(true)
		if _skip_suppress_videos:
			return
		for vs in _video_slots:
			if str(vs["bound_slot_key"]) == slot_key:
				_apply_video_slot_geometry(vs, slot_dict)
				var cw: Control = vs["clip_wrapper"]
				cw.visible = bool(slot_dict.get("visible", true)) and bool(vs["playing"]) and not bool(vs["missing_ogv"])
				return
		_apply_video_slot_upsert(slot_key, slot_dict)
		return
	if not _slots.has(slot_key):
		return
	var s: Dictionary = _slots[slot_key]
	var asset := str(slot_dict.get("asset", ""))
	if asset.is_empty():
		return
	if not bool(s["active"]) or str(s["asset"]) != asset:
		_apply_slot_upsert(slot_dict)
		return
	_apply_slot_clip_rect(s, slot_dict)
	var root: Control = s["root"]
	var meta: Dictionary = s["meta"]
	var base_x := int(meta.get("base_x", 0))
	var base_y := int(meta.get("base_y", 0))
	var anchor_x := float(meta.get("anchor_x", 0))
	var anchor_y := float(meta.get("anchor_y", 0))
	var bbox_x := float(meta.get("bbox_x", 0))
	var bbox_y := float(meta.get("bbox_y", 0))
	var lx := float(slot_dict.get("x", 0))
	var ly := float(slot_dict.get("y", 0))
	var has_parent_plane := bool(slot_dict.get("has_parent_plane", false))
	var logical_w := float(meta.get("logical_w", root.size.x))
	var logical_h := float(meta.get("logical_h", root.size.y))
	if base_x != 0 or base_y != 0:
		root.pivot_offset = Vector2(anchor_x, anchor_y)
	elif has_parent_plane:
		# 绑定至 pl 父平面且无自身 base 锚点时，Rust 仿射按局部原点 (0,0) 算得世界坐标，pivot 必须为 (0,0) 防止双倍中心偏移！
		root.pivot_offset = Vector2.ZERO
	else:
		root.pivot_offset = Vector2(logical_w * 0.5, logical_h * 0.5)
	s["logical_x"] = lx
	s["logical_y"] = ly
	var clip_origin: Vector2 = s["clip_origin"]
	root.position = _compute_root_pos(lx, ly, base_x, base_y, anchor_x, anchor_y, bbox_x, bbox_y) - clip_origin
	root.scale = Vector2(float(slot_dict.get("scale_x", 1.0)), float(slot_dict.get("scale_y", 1.0)))
	root.rotation_degrees = float(slot_dict.get("rot_deg", 0.0))
	root.modulate = Color(1.0, 1.0, 1.0, clampf(float(slot_dict.get("alpha", 255)) / 255.0, 0.0, 1.0))
	root.visible = bool(slot_dict.get("visible", true))


func _apply_slot_upsert(slot_dict: Dictionary) -> void:
	var slot_key := str(slot_dict.get("slot_key", ""))
	var video_asset := str(slot_dict.get("video_asset", "")).strip_edges()
	if not video_asset.is_empty():
		if _slots.has(slot_key) and bool(_slots[slot_key]["active"]):
			_clear_sprite_slot_only(slot_key)
		_apply_video_slot_upsert(slot_key, slot_dict)
		return
	_desired_video_slots.erase(slot_key)
	_finished_oneshot_videos.erase(slot_key)
	_release_video_slot_for_key(slot_key)
	if not _slots.has(slot_key):
		return
	var s: Dictionary = _slots[slot_key]
	var asset := str(slot_dict.get("asset", ""))
	if asset.is_empty():
		_clear_slot(slot_key)
		return

	# 先终止该槽位上的旧补间与抖动，严防旧 Tween 在下一帧覆盖新下发的终态属性
	_kill_slot_tweens(s)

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

	# 应用分屏裁剪容器与几何外观属性
	_apply_slot_clip_rect(s, slot_dict)
	var cw: Control = s["clip_wrapper"]
	var root: Control = s["root"]
	var sprite: TextureRect = s["sprite"]
	var meta: Dictionary = s["meta"]
	var base_x := int(meta.get("base_x", 0))
	var base_y := int(meta.get("base_y", 0))
	var anchor_x := float(meta.get("anchor_x", 0))
	var anchor_y := float(meta.get("anchor_y", 0))
	var bbox_x := float(meta.get("bbox_x", 0))
	var bbox_y := float(meta.get("bbox_y", 0))

	var lx := float(slot_dict.get("x", 0))
	var ly := float(slot_dict.get("y", 0))
	var has_parent_plane := bool(slot_dict.get("has_parent_plane", false))
	var logical_w := float(meta.get("logical_w", root.size.x))
	var logical_h := float(meta.get("logical_h", root.size.y))
	if base_x != 0 or base_y != 0:
		root.pivot_offset = Vector2(anchor_x, anchor_y)
	elif has_parent_plane:
		# 绑定至 pl 父平面且无自身 base 锚点时，Rust 仿射按局部原点 (0,0) 算得世界坐标，pivot 必须为 (0,0) 防止双倍中心偏移！
		root.pivot_offset = Vector2.ZERO
	else:
		root.pivot_offset = Vector2(logical_w * 0.5, logical_h * 0.5)
	s["logical_x"] = lx
	s["logical_y"] = ly
	var clip_origin: Vector2 = s["clip_origin"]
	root.position = _compute_root_pos(lx, ly, base_x, base_y, anchor_x, anchor_y, bbox_x, bbox_y) - clip_origin
	root.scale = Vector2(float(slot_dict.get("scale_x", 1.0)), float(slot_dict.get("scale_y", 1.0)))
	root.rotation_degrees = float(slot_dict.get("rot_deg", 0.0))
	root.modulate = Color(1.0, 1.0, 1.0, clampf(float(slot_dict.get("alpha", 255)) / 255.0, 0.0, 1.0))
	root.visible = bool(slot_dict.get("visible", true))
	var z_ord := int(slot_dict.get("z_order", 0))
	s["z_order"] = z_ord
	cw.z_index = clampi(z_ord, -4000, 3900)
	root.z_index = 0

	# 色调与滤镜（normal / sepia / mono / negative + tone_rgb）
	var cm_str := str(slot_dict.get("color_mode", "normal"))
	var tr := float(slot_dict.get("tone_r", 1.0))
	var tg := float(slot_dict.get("tone_g", 1.0))
	var tb := float(slot_dict.get("tone_b", 1.0))
	var cm_int := 0
	match cm_str:
		"sepia": cm_int = 1
		"mono": cm_int = 2
		"negative": cm_int = 3
	var need_filter := (cm_int != 0) or absf(tr - 1.0) > 0.01 or absf(tg - 1.0) > 0.01 or absf(tb - 1.0) > 0.01
	if need_filter and _slot_filter_shader != null:
		var fmat: ShaderMaterial = s["filter_mat"]
		if fmat == null:
			fmat = ShaderMaterial.new()
			fmat.shader = _slot_filter_shader
			s["filter_mat"] = fmat
		fmat.set_shader_parameter("color_mode", cm_int)
		fmat.set_shader_parameter("tone_rgb", Vector3(tr, tg, tb))
		sprite.material = fmat
	else:
		sprite.material = null


func _compute_root_pos(
	lx: float, ly: float,
	base_x: int, base_y: int,
	anchor_x: float, anchor_y: float,
	bbox_x: float, bbox_y: float
) -> Vector2:
	if base_x != 0 or base_y != 0:
		return Vector2(lx - anchor_x, ly - anchor_y)
	return Vector2(lx + bbox_x, ly + bbox_y)


## 执行单槽位独立抖动补间（shake / quake），作用在独立 ShakePivot 上与 move 补间零冲突。
func _apply_slot_shake(m: Dictionary) -> void:
	var slot_key := str(m.get("slot_key", ""))
	if not _slots.has(slot_key):
		return
	var s: Dictionary = _slots[slot_key]
	if not bool(s["active"]):
		return
	var dur_sec := maxf(float(m.get("duration_ms", 0)) / 1000.0, 0.016)
	var spivot: Control = s["shake_pivot"]
	var stw: Variant = s.get("shake_tween", null)
	if stw is Tween and stw.is_valid():
		stw.kill()
	spivot.position = Vector2.ZERO
	var amp_x := float(m.get("amp_x", 10))
	var amp_y := float(m.get("amp_y", 10))
	var cycles := maxi(int(m.get("cycles", 4)), 1)
	var step_t := dur_sec / float(cycles * 2 + 1)
	var tw := create_tween()
	for i in range(cycles):
		var decay := 1.0 - (float(i) / float(cycles + 1)) * 0.5
		tw.tween_property(spivot, "position", Vector2(amp_x * decay, -amp_y * decay), step_t)
		tw.tween_property(spivot, "position", Vector2(-amp_x * decay, amp_y * decay), step_t)
	tw.tween_property(spivot, "position", Vector2.ZERO, step_t)
	s["shake_tween"] = tw


## 执行单槽位并行连续补间动画（move / fade / scale / rot 同一并行 Tween 共存，绝不互相打断）。
func _apply_slot_parallel_motions(slot_key: String, motion_list: Array) -> void:
	if not _slots.has(slot_key) or motion_list.is_empty():
		return
	var s: Dictionary = _slots[slot_key]
	if not bool(s["active"]):
		return
	var root: Control = s["root"]
	var meta: Dictionary = s["meta"]
	var base_x := int(meta.get("base_x", 0))
	var base_y := int(meta.get("base_y", 0))
	var anchor_x := float(meta.get("anchor_x", 0))
	var anchor_y := float(meta.get("anchor_y", 0))
	var bbox_x := float(meta.get("bbox_x", 0))
	var bbox_y := float(meta.get("bbox_y", 0))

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
				var clip_origin: Vector2 = s["clip_origin"]
				var from_p := _compute_root_pos(float(m.get("from_x", 0)), float(m.get("from_y", 0)), base_x, base_y, anchor_x, anchor_y, bbox_x, bbox_y) - clip_origin
				var to_p := _compute_root_pos(float(m.get("to_x", 0)), float(m.get("to_y", 0)), base_x, base_y, anchor_x, anchor_y, bbox_x, bbox_y) - clip_origin
				root.position = from_p
				var prop := tw.tween_property(root, "position", to_p, dur_sec)
				match str(m.get("ease", "linear")):
					"ease_in": prop.set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_IN)
					"ease_out": prop.set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_OUT)
					"ease_in_out": prop.set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
			"fade":
				var fa := clampf(float(m.get("from_alpha", 0)) / 255.0, 0.0, 1.0)
				var ta := clampf(float(m.get("to_alpha", 255)) / 255.0, 0.0, 1.0)
				root.modulate.a = fa
				tw.tween_property(root, "modulate:a", ta, dur_sec)
			"scale":
				root.scale = Vector2(float(m.get("from_sx", 1.0)), float(m.get("from_sy", 1.0)))
				tw.tween_property(root, "scale", Vector2(float(m.get("to_sx", 1.0)), float(m.get("to_sy", 1.0))), dur_sec)
			"rot":
				root.rotation_degrees = float(m.get("from_deg", 0.0))
				tw.tween_property(root, "rotation_degrees", float(m.get("to_deg", 0.0)), dur_sec)
	s["tween"] = tw


## 启动一次 GLES3 转场 Shader（支持外部直接触发验收全部 4 种模式：wipe / rwipe / wipe2 / rwmos）。
func start_shader_transition(kind: String, duration_ms: int, mask_name: String = "", old_tex: ImageTexture = null) -> void:
	if _transition_mat == null or _transition_rect == null:
		return
	finish_transition_immediately()

	var tex_to_use := old_tex
	if tex_to_use == null:
		var snap := _capture_pure_stage_image(int(_logical_size.x), int(_logical_size.y), false)
		if snap != null and not snap.is_empty():
			tex_to_use = ImageTexture.create_from_image(snap)
	if tex_to_use == null:
		return

	_old_snapshot_tex = tex_to_use
	_active_transition_kind = kind
	var mode_int := 0
	match kind.to_lower():
		"fade": mode_int = 0
		"wipe": mode_int = 1
		"rwipe": mode_int = 2
		"wipe2": mode_int = 3
		"rwmos", "mosaic": mode_int = 4
		_: mode_int = 0

	var mask_tex: Texture2D = null
	if not mask_name.is_empty() and _runtime != null:
		mask_tex = _runtime.call("load_wipe_mask_texture", mask_name)

	_transition_mat.set_shader_parameter("old_tex", _old_snapshot_tex)
	_transition_mat.set_shader_parameter("mask_tex", mask_tex)
	_transition_mat.set_shader_parameter("has_mask", 1 if mask_tex != null else 0)
	_transition_mat.set_shader_parameter("mode", mode_int)
	_transition_mat.set_shader_parameter("progress", 0.0)
	_transition_rect.visible = true

	var dur_sec := maxf(float(duration_ms) / 1000.0, 0.05)
	_transition_tween = create_tween()
	_transition_tween.tween_method(
		func(p: float) -> void:
			if _transition_mat != null:
				_transition_mat.set_shader_parameter("progress", p),
		0.0,
		1.0,
		dur_sec
	)
	_transition_tween.tween_callback(finish_transition_immediately)


## 转场结束帧立即隐藏转场层并将 old_tex / mask_tex 置 null 释放显存！
func finish_transition_immediately() -> void:
	if _transition_tween != null and _transition_tween.is_valid():
		_transition_tween.kill()
	_transition_tween = null
	if _transition_rect != null:
		_transition_rect.visible = false
	if _transition_mat != null:
		_transition_mat.set_shader_parameter("old_tex", null)
		_transition_mat.set_shader_parameter("mask_tex", null)
		_transition_mat.set_shader_parameter("has_mask", 0)
		_transition_mat.set_shader_parameter("progress", 0.0)
	_old_snapshot_tex = null
	_active_transition_kind = ""


func is_transition_active() -> bool:
	return _transition_rect != null and _transition_rect.visible


## 截取纯舞台 192×108 缩略图（严禁包含 HUD，严格 <= 15KB JPEG，供 Batch 3B 11 页签 Save/Load 使用）。
func capture_stage_thumbnail() -> PackedByteArray:
	var img := _capture_pure_stage_image(192, 108, false)
	if img == null or img.is_empty():
		return PackedByteArray()
	img.convert(Image.FORMAT_RGB8)
	var jpg := img.save_jpg_to_buffer(0.75)
	if jpg.size() > 15360:
		jpg = img.save_jpg_to_buffer(0.55)
	if jpg.size() > 15360:
		jpg = img.save_jpg_to_buffer(0.35)
	return jpg


## 纯舞台抓拍（无常驻双 SubViewport）：
## - 若 HUD 未显示且允许直接抓屏，优先读当前 Viewport 纹理（微秒级）；
## - 否则在 CPU 按 z_order 合并当前活跃舞台槽位至指定尺寸，100% 排除 HUD 与弹窗干扰。
func _capture_pure_stage_image(target_w: int, target_h: int, allow_viewport_grab: bool) -> Image:
	var tw := maxi(target_w, 16)
	var th := maxi(target_h, 16)
	if allow_viewport_grab:
		var vp := get_viewport()
		if vp != null and vp.get_texture() != null:
			var vp_img := vp.get_texture().get_image()
			if vp_img != null and not vp_img.is_empty():
				if vp_img.get_width() != tw or vp_img.get_height() != th:
					vp_img.resize(tw, th, Image.INTERPOLATE_BILINEAR)
				return vp_img

	var canvas := Image.create(tw, th, false, Image.FORMAT_RGBA8)
	canvas.fill(Color(0.0, 0.0, 0.0, 1.0))

	var active_list: Array = []
	for slot_key in _slots:
		var s: Dictionary = _slots[slot_key]
		if not bool(s["active"]):
			continue
		var root: Control = s["root"]
		if not root.visible or root.modulate.a <= 0.01:
			continue
		active_list.append(s)
	active_list.sort_custom(func(a: Dictionary, b: Dictionary) -> bool: return int(a["z_order"]) < int(b["z_order"]))

	var sx := float(tw) / maxf(_logical_size.x, 1.0)
	var sy := float(th) / maxf(_logical_size.y, 1.0)

	for s in active_list:
		var sprite: TextureRect = s["sprite"]
		var root: Control = s["root"]
		var spivot: Control = s["shake_pivot"]
		if sprite.texture == null:
			continue
		var alpha_f := clampf(root.modulate.a, 0.0, 1.0)
		var clip_origin: Vector2 = s["clip_origin"]
		var has_clip := bool(s.get("has_clip_rect", false))
		var clip_px := Rect2i(0, 0, tw, th)
		if has_clip:
			var cr: Rect2 = s["clip_rect"]
			var cx0 := clampi(int(round(cr.position.x * sx)), 0, tw)
			var cy0 := clampi(int(round(cr.position.y * sy)), 0, th)
			var cx1 := clampi(int(round(cr.end.x * sx)), cx0, tw)
			var cy1 := clampi(int(round(cr.end.y * sy)), cy0, th)
			clip_px = Rect2i(cx0, cy0, cx1 - cx0, cy1 - cy0)
			if clip_px.size.x <= 0 or clip_px.size.y <= 0:
				continue
		var world_x := clip_origin.x + root.position.x
		var world_y := clip_origin.y + root.position.y
		var base_dst_x := (world_x + spivot.position.x * root.scale.x + root.pivot_offset.x * (1.0 - root.scale.x)) * sx
		var base_dst_y := (world_y + spivot.position.y * root.scale.y + root.pivot_offset.y * (1.0 - root.scale.y)) * sy
		_blit_tex_to_canvas(
			canvas,
			sprite.texture,
			int(round(base_dst_x)),
			int(round(base_dst_y)),
			maxi(int(round(root.size.x * root.scale.x * sx)), 1),
			maxi(int(round(root.size.y * root.scale.y * sy)), 1),
			alpha_f,
			clip_px
		)

	return canvas


func _blit_tex_to_canvas(canvas: Image, tex: Texture2D, dst_x: int, dst_y: int, draw_w: int, draw_h: int, alpha_f: float, clip_px: Rect2i = Rect2i()) -> void:
	var src_img := tex.get_image()
	if src_img == null or src_img.is_empty():
		return
	if src_img.get_format() != Image.FORMAT_RGBA8:
		src_img.convert(Image.FORMAT_RGBA8)
	if src_img.get_width() != draw_w or src_img.get_height() != draw_h:
		src_img.resize(draw_w, draw_h, Image.INTERPOLATE_BILINEAR)
	if alpha_f < 0.995:
		var raw := src_img.get_data()
		var n := raw.size()
		var i := 3
		while i < n:
			raw[i] = int(round(float(raw[i]) * alpha_f))
			i += 4
		src_img = Image.create_from_data(draw_w, draw_h, false, Image.FORMAT_RGBA8, raw)
	if clip_px.size.x > 0 and clip_px.size.y > 0:
		var dst_rect := Rect2i(dst_x, dst_y, draw_w, draw_h)
		var inter := dst_rect.intersection(clip_px)
		if inter.size.x <= 0 or inter.size.y <= 0:
			return
		var src_rect := Rect2i(inter.position.x - dst_x, inter.position.y - dst_y, inter.size.x, inter.size.y)
		canvas.blend_rect(src_img, src_rect, inter.position)
	else:
		canvas.blend_rect(src_img, Rect2i(0, 0, draw_w, draw_h), Vector2i(dst_x, dst_y))


func _count_subtree_nodes(node: Node) -> int:
	if node == null:
		return 0
	var total := 0
	for child in node.get_children():
		total += 1 + _count_subtree_nodes(child)
	return total


## 返回固定 Slot 池与动画监控统计（供自动化回归脚本校验 0 add_child、补间、视频槽与裁剪工作）。
func get_pool_stats() -> Dictionary:
	var active_cnt := 0
	var clipped_cnt := 0
	var patch_node_cnt := 0
	for k in _slots:
		var s: Dictionary = _slots[k]
		var spivot: Control = s["shake_pivot"]
		if spivot.get_node_or_null("BlinkPatch") != null:
			patch_node_cnt += 1
		if spivot.get_node_or_null("LipPatch") != null:
			patch_node_cnt += 1
		if bool(s["active"]):
			active_cnt += 1
			if bool(s.get("has_clip_rect", false)):
				clipped_cnt += 1
	var video_active := 0
	for vs in _video_slots:
		if not str(vs["bound_slot_key"]).is_empty():
			video_active += 1
	return {
		"total_slots": _slots.size(),
		"active_slots": active_cnt,
		"clipped_slots": clipped_cnt,
		"video_slots_total": _video_slots.size(),
		"video_slots_active": video_active,
		"video_purge_count": _video_purge_count,
		"initial_children": _initial_slot_container_children,
		"current_children": _slot_container.get_child_count() if _slot_container != null else 0,
		"initial_total_slot_nodes": _initial_total_slot_nodes,
		"current_total_slot_nodes": _count_subtree_nodes(_slot_container),
		"patch_node_count": patch_node_cnt,
		"runtime_add_child_count": _runtime_add_child_count,
		"transition_active": is_transition_active(),
		"old_tex_alive": _old_snapshot_tex != null,
	}


func get_video_pool_stats() -> Dictionary:
	var items: Array[Dictionary] = []
	for vs in _video_slots:
		var vp: VideoStreamPlayer = vs["player"]
		items.append({
			"pool_idx": int(vs["pool_idx"]),
			"bound_slot_key": str(vs["bound_slot_key"]),
			"video_asset": str(vs["video_asset"]),
			"playing": bool(vs["playing"]),
			"loop": bool(vs["loop"]),
			"missing_ogv": bool(vs["missing_ogv"]),
			"stream_is_null": vp == null or vp.stream == null,
			"is_player_playing": vp != null and vp.is_playing(),
			"visible": (vs["clip_wrapper"] as Control).visible,
			"position": (vs["root"] as Control).position,
			"global_rect": (vs["root"] as Control).get_global_rect(),
			"z_order": int(vs["z_order"]),
			"has_clip_rect": bool(vs["has_clip_rect"]),
		})
	return {
		"pool_size": _video_slots.size(),
		"purge_count": _video_purge_count,
		"last_purge_bytes": _last_video_purge_bytes,
		"skip_suppressed": _skip_suppress_videos,
		"slots": items,
	}


func get_slot_debug_state(slot_key: String) -> Dictionary:
	if not _slots.has(slot_key):
		return {}
	var s: Dictionary = _slots[slot_key]
	var cw: Control = s["clip_wrapper"]
	var root: Control = s["root"]
	var spivot: Control = s["shake_pivot"]
	var tw: Variant = s.get("tween", null)
	var stw: Variant = s.get("shake_tween", null)
	return {
		"active": bool(s["active"]),
		"asset": str(s["asset"]),
		"position": root.position + (s["clip_origin"] as Vector2),
		"local_position": root.position,
		"shake_offset": spivot.position,
		"scale": root.scale,
		"rotation_degrees": root.rotation_degrees,
		"alpha": root.modulate.a,
		"visible": root.visible,
		"has_clip_rect": bool(s.get("has_clip_rect", false)),
		"clip_contents": cw.clip_contents,
		"clip_rect": s.get("clip_rect", Rect2()),
		"z_index": cw.z_index,
		"tween_running": tw is Tween and tw.is_valid(),
		"shake_running": stw is Tween and stw.is_valid(),
	}


func _exit_tree() -> void:
	finish_transition_immediately()
	clear_all_slots()
