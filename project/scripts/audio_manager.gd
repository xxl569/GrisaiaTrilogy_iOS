extends Node
class_name AudioManager
## 音频总线与播放器管理（BGM 线性淡入淡出转 dB + 8 路 SE 固定池 + 26 路角色独立音量语音 + iOS 暂停/恢复）。

const SE_POOL_SIZE := 8
const MUTE_DB := -80.0
const MIN_LINEAR := 0.0001

var _runtime: Node = null
var _bgm_player: AudioStreamPlayer = null
var _voice_player: AudioStreamPlayer = null
var _sysvoice_player: AudioStreamPlayer = null
var _sample_voice_player: AudioStreamPlayer = null
var _se_players: Array[AudioStreamPlayer] = []
var _se_tweens: Array = []
var _se_track_linears: PackedFloat32Array = PackedFloat32Array()

var _bgm_name: String = ""
var _bgm_track_linear: float = 1.0
var _bgm_tween: Tween = null
var _bgm_paused_for_movie: bool = false
var _lifecycle_paused: bool = false
var _last_voice_channel: int = -1
var _last_sample_char_id: int = -1
var _last_sysvoice_asset: String = ""
var _last_sample_asset: String = ""


## 线性音量（0.0..1.0）转换为 dB，严格静音阈值 -80.0 dB。
static func linear_vol_to_db(v: float) -> float:
	if v <= MIN_LINEAR:
		return MUTE_DB
	return linear_to_db(clampf(v, MIN_LINEAR, 1.0))


func _ready() -> void:
	_bgm_player = AudioStreamPlayer.new()
	_bgm_player.name = "BgmPlayer"
	add_child(_bgm_player)

	_voice_player = AudioStreamPlayer.new()
	_voice_player.name = "VoicePlayer"
	add_child(_voice_player)

	# 独占独立 System Voice 播放器：绝不覆盖/销毁挂起的剧情 VOICE，狂点切角色先 stop() 防叠音
	_sysvoice_player = AudioStreamPlayer.new()
	_sysvoice_player.name = "SysVoicePlayer"
	add_child(_sysvoice_player)

	# 独占独立试听播放器（Sound 页 8 路角色音量试听，不影响剧情 VOICE）
	_sample_voice_player = AudioStreamPlayer.new()
	_sample_voice_player.name = "SampleVoicePlayer"
	add_child(_sample_voice_player)

	# 预分配固定 8 路 SE 播放器池，运行期零 add_child
	for i in range(SE_POOL_SIZE):
		var p := AudioStreamPlayer.new()
		p.name = "SePlayer_%d" % i
		add_child(p)
		_se_players.append(p)
		_se_tweens.append(null)
		_se_track_linears.append(1.0)


func setup(runtime_node: Node) -> void:
	_runtime = runtime_node
	refresh_volumes_from_prefs()


func _get_prefs() -> Dictionary:
	if _runtime != null and _runtime.has_method("get_preferences"):
		return _runtime.call("get_preferences")
	return {
		"master_volume": 1.0,
		"bgm_volume": 0.8,
		"se_volume": 0.85,
		"voice_volume": 1.0,
		"movie_volume": 0.9,
	}


func get_effective_bgm_linear(track_linear: float) -> float:
	var prefs := _get_prefs()
	if not bool(prefs.get("bgm_enabled", true)):
		return 0.0
	var master := float(prefs.get("master_volume", 1.0))
	var bgm_v := float(prefs.get("bgm_volume", 0.8))
	return clampf(master * bgm_v * track_linear, 0.0, 1.0)


func get_effective_se_linear(track_linear: float) -> float:
	var prefs := _get_prefs()
	if not bool(prefs.get("se_enabled", true)):
		return 0.0
	var master := float(prefs.get("master_volume", 1.0))
	var se_v := float(prefs.get("se_volume", 0.85))
	return clampf(master * se_v * track_linear, 0.0, 1.0)


func get_effective_sysvoice_linear() -> float:
	var prefs := _get_prefs()
	if not bool(prefs.get("sysvoice_enabled", true)):
		return 0.0
	var master := float(prefs.get("master_volume", 1.0))
	var sv := float(prefs.get("sysvoice_volume", 0.9))
	return clampf(master * sv, 0.0, 1.0)


func get_effective_movie_db(script_vol_percent: int) -> float:
	var prefs := _get_prefs()
	var master := float(prefs.get("master_volume", 1.0))
	var mv := float(prefs.get("movie_volume", 0.9))
	var lin := clampf(master * mv * clampf(float(script_vol_percent) / 100.0, 0.0, 1.0), 0.0, 1.0)
	return linear_vol_to_db(lin)


func refresh_volumes_from_prefs() -> void:
	if _bgm_player != null:
		_bgm_player.volume_db = linear_vol_to_db(get_effective_bgm_linear(_bgm_track_linear))
	if _voice_player != null and _last_voice_channel >= 0 and _runtime != null:
		var eff := float(_runtime.call("get_effective_voice_volume", _last_voice_channel))
		_voice_player.volume_db = linear_vol_to_db(eff)
	if _sysvoice_player != null:
		_sysvoice_player.volume_db = linear_vol_to_db(get_effective_sysvoice_linear())
	if _sample_voice_player != null and _last_sample_char_id >= 0 and _runtime != null:
		var seff := float(_runtime.call("get_effective_voice_volume", _last_sample_char_id))
		_sample_voice_player.volume_db = linear_vol_to_db(seff)
	for i in range(_se_players.size()):
		if _se_players[i].stream != null:
			_se_players[i].volume_db = linear_vol_to_db(get_effective_se_linear(_se_track_linears[i]))


func _kill_se_tween(idx: int) -> void:
	if idx < 0 or idx >= _se_tweens.size():
		return
	var tw: Variant = _se_tweens[idx]
	if tw is Tween and tw.is_valid():
		tw.kill()
	_se_tweens[idx] = null


func _set_bgm_linear_step(v: float) -> void:
	_bgm_track_linear = clampf(v, 0.0, 1.0)
	if _bgm_player != null:
		_bgm_player.volume_db = linear_vol_to_db(get_effective_bgm_linear(_bgm_track_linear))


func apply_audio_deltas(deltas: Array) -> void:
	if _runtime == null or deltas.is_empty():
		return
	for raw in deltas:
		if not (raw is Dictionary):
			continue
		var d: Dictionary = raw
		var op := str(d.get("op", ""))
		match op:
			"play_bgm":
				_handle_play_bgm(
					str(d.get("name", "")),
					float(d.get("volume", 1.0)),
					int(d.get("fade_ms", 0)),
					bool(d.get("loop_all", true))
				)
			"stop_bgm":
				_handle_stop_bgm(int(d.get("fade_ms", 0)))
			"set_bgm_volume":
				_handle_set_bgm_volume(float(d.get("volume", 1.0)), int(d.get("fade_ms", 0)))
			"play_se":
				_handle_play_se(
					int(d.get("slot", 0)),
					str(d.get("name", "")),
					bool(d.get("looping", false)),
					float(d.get("volume", 1.0)),
					int(d.get("fade_ms", 0))
				)
			"stop_se":
				_handle_stop_se(int(d.get("slot", -1)), int(d.get("fade_ms", 0)))
			"set_se_volume":
				_handle_set_se_volume(
					int(d.get("slot", 0)),
					float(d.get("volume", 1.0)),
					int(d.get("fade_ms", 0))
				)
			"play_voice":
				_handle_play_voice(
					str(d.get("name", "")),
					int(d.get("channel_id", 0)),
					bool(d.get("interrupt_prev", true))
				)
			"stop_voice":
				stop_voice()


func _handle_play_bgm(bgm_name: String, vol: float, fade_ms: int, loop_all: bool) -> void:
	var norm := bgm_name.strip_edges().to_lower()
	if norm.is_empty():
		return
	if _bgm_tween != null and _bgm_tween.is_valid():
		_bgm_tween.kill()
		_bgm_tween = null

	if norm == _bgm_name and _bgm_player.playing:
		_handle_set_bgm_volume(vol, fade_ms)
		return

	var stream: AudioStreamOggVorbis = _runtime.call("load_audio_stream", "bgm", norm)
	if stream == null:
		return
	# 显式强制设置整曲循环，严禁依赖默认 false
	stream.loop = loop_all
	_bgm_name = norm
	_bgm_player.stream = stream
	_bgm_player.stream_paused = false
	if fade_ms > 0:
		_set_bgm_linear_step(0.0)
		_bgm_player.play()
		_bgm_tween = create_tween()
		_bgm_tween.tween_method(_set_bgm_linear_step, 0.0, clampf(vol, 0.0, 1.0), float(fade_ms) / 1000.0)
	else:
		_set_bgm_linear_step(vol)
		_bgm_player.play()
	if _bgm_paused_for_movie or _lifecycle_paused:
		_bgm_player.stream_paused = true


func _handle_stop_bgm(fade_ms: int) -> void:
	if _bgm_tween != null and _bgm_tween.is_valid():
		_bgm_tween.kill()
		_bgm_tween = null
	if fade_ms > 0 and _bgm_player.playing:
		var start_v := _bgm_track_linear
		_bgm_tween = create_tween()
		_bgm_tween.tween_method(_set_bgm_linear_step, start_v, 0.0, float(fade_ms) / 1000.0)
		_bgm_tween.tween_callback(func() -> void:
			_bgm_player.stop()
			_bgm_player.stream = null
			_bgm_name = ""
		)
	else:
		_bgm_player.stop()
		_bgm_player.stream = null
		_bgm_name = ""
		_bgm_track_linear = 0.0


func _handle_set_bgm_volume(vol: float, fade_ms: int) -> void:
	if _bgm_tween != null and _bgm_tween.is_valid():
		_bgm_tween.kill()
		_bgm_tween = null
	var target := clampf(vol, 0.0, 1.0)
	if fade_ms > 0:
		var start_v := _bgm_track_linear
		_bgm_tween = create_tween()
		_bgm_tween.tween_method(_set_bgm_linear_step, start_v, target, float(fade_ms) / 1000.0)
	else:
		_set_bgm_linear_step(target)


func _handle_play_se(slot: int, se_name: String, looping: bool, vol: float, fade_ms: int) -> void:
	var idx := clampi(slot, 0, SE_POOL_SIZE - 1)
	_kill_se_tween(idx)
	var player := _se_players[idx]
	var stream: AudioStreamOggVorbis = _runtime.call("load_audio_stream", "se", se_name)
	if stream == null:
		return
	stream.loop = looping
	player.stream = stream
	player.stream_paused = _lifecycle_paused
	var clamped_vol := clampf(vol, 0.0, 1.0)
	if fade_ms > 0:
		_se_track_linears[idx] = 0.0
		player.volume_db = MUTE_DB
		player.play()
		var tw := create_tween()
		tw.tween_method(func(v: float) -> void:
			_se_track_linears[idx] = v
			player.volume_db = linear_vol_to_db(get_effective_se_linear(v)),
			0.0, clamped_vol, float(fade_ms) / 1000.0
		)
		_se_tweens[idx] = tw
	else:
		_se_track_linears[idx] = clamped_vol
		player.volume_db = linear_vol_to_db(get_effective_se_linear(clamped_vol))
		player.play()


func _handle_stop_se(slot: int, fade_ms: int) -> void:
	if slot < 0:
		for i in range(_se_players.size()):
			_stop_single_se(i, fade_ms)
	else:
		var idx := clampi(slot, 0, SE_POOL_SIZE - 1)
		_stop_single_se(idx, fade_ms)


func _stop_single_se(idx: int, fade_ms: int) -> void:
	_kill_se_tween(idx)
	var player := _se_players[idx]
	if not player.playing:
		player.stream = null
		_se_track_linears[idx] = 0.0
		return
	if fade_ms > 0:
		var start_v := _se_track_linears[idx]
		var tw := create_tween()
		tw.tween_method(func(v: float) -> void:
			_se_track_linears[idx] = v
			player.volume_db = linear_vol_to_db(get_effective_se_linear(v)),
			start_v, 0.0, float(fade_ms) / 1000.0
		)
		tw.tween_callback(func() -> void:
			player.stop()
			player.stream = null
			_se_track_linears[idx] = 0.0
			_se_tweens[idx] = null
		)
		_se_tweens[idx] = tw
	else:
		player.stop()
		player.stream = null
		_se_track_linears[idx] = 0.0


func _handle_set_se_volume(slot: int, vol: float, fade_ms: int) -> void:
	var idx := clampi(slot, 0, SE_POOL_SIZE - 1)
	_kill_se_tween(idx)
	var player := _se_players[idx]
	var target_v := clampf(vol, 0.0, 1.0)
	if fade_ms > 0:
		var start_v := _se_track_linears[idx]
		var tw := create_tween()
		tw.tween_method(func(v: float) -> void:
			_se_track_linears[idx] = v
			player.volume_db = linear_vol_to_db(get_effective_se_linear(v)),
			start_v, target_v, float(fade_ms) / 1000.0
		)
		_se_tweens[idx] = tw
	else:
		_se_track_linears[idx] = target_v
		player.volume_db = linear_vol_to_db(get_effective_se_linear(target_v))


func _handle_play_voice(voice_name: String, channel_id: int, interrupt_prev: bool) -> void:
	if interrupt_prev:
		_voice_player.stop()
	var stream: AudioStreamOggVorbis = _runtime.call("load_audio_stream", "pcm", voice_name)
	if stream == null:
		return
	stream.loop = false
	_last_voice_channel = channel_id
	var eff := float(_runtime.call("get_effective_voice_volume", channel_id))
	_voice_player.stream = stream
	_voice_player.volume_db = linear_vol_to_db(eff)
	_voice_player.stream_paused = _lifecycle_paused
	_voice_player.play()


func stop_voice() -> void:
	if _voice_player != null:
		_voice_player.stop()
		_voice_player.stream = null


func is_voice_playing() -> bool:
	return _voice_player != null and _voice_player.playing and not _voice_player.stream_paused


## 按语义事件播放当前角色的 System Voice（走独立 _sysvoice_player，先 stop() 防叠音，绝不破坏剧情 VOICE）。
func play_sysvoice_event(event_id: String) -> bool:
	if _runtime == null or _sysvoice_player == null:
		return false
	var asset_name := str(_runtime.call("resolve_sysvoice_asset", event_id)).strip_edges()
	if asset_name.is_empty():
		return false
	return play_sysvoice_asset(asset_name)


## 直接在独占 _sysvoice_player 播放指定 System Voice 音频（狂点切换立即 stop() 上一条）。
func play_sysvoice_asset(asset_name: String) -> bool:
	if _runtime == null or _sysvoice_player == null:
		return false
	var norm := asset_name.strip_edges().to_lower()
	if norm.is_empty():
		return false
	var lin := get_effective_sysvoice_linear()
	if lin <= MIN_LINEAR:
		stop_sysvoice()
		return false
	# 停止上条系统语音与角色试听防叠音（绝不触碰挂起的剧情 _voice_player）
	stop_char_sample()
	_sysvoice_player.stop()
	_sysvoice_player.stream = null
	var stream: AudioStreamOggVorbis = _runtime.call("load_audio_stream", "se", norm)
	if stream == null:
		return false
	stream.loop = false
	_last_sysvoice_asset = norm
	_sysvoice_player.stream = stream
	_sysvoice_player.volume_db = linear_vol_to_db(lin)
	_sysvoice_player.stream_paused = _lifecycle_paused
	_sysvoice_player.play()
	return true


func stop_sysvoice() -> void:
	if _sysvoice_player != null:
		_sysvoice_player.stop()
		_sysvoice_player.stream = null


## Sound 页 8 路角色试听（独占 _sample_voice_player，不破坏剧情 VOICE，狂点立即 stop()）。
func play_char_sample(char_id: int, asset_name: String) -> bool:
	if _runtime == null or _sample_voice_player == null:
		return false
	var norm := asset_name.strip_edges().to_lower()
	if norm.is_empty():
		return false
	# 停止上条角色试听与系统语音防叠音（绝不触碰挂起的剧情 _voice_player）
	stop_sysvoice()
	_sample_voice_player.stop()
	_sample_voice_player.stream = null
	var eff := float(_runtime.call("get_effective_voice_volume", char_id))
	if eff <= MIN_LINEAR:
		return false
	var stream: AudioStreamOggVorbis = _runtime.call("load_audio_stream", "se", norm)
	if stream == null:
		return false
	stream.loop = false
	_last_sample_char_id = char_id
	_last_sample_asset = norm
	_sample_voice_player.stream = stream
	_sample_voice_player.volume_db = linear_vol_to_db(eff)
	_sample_voice_player.stream_paused = _lifecycle_paused
	_sample_voice_player.play()
	return true


func stop_char_sample() -> void:
	if _sample_voice_player != null:
		_sample_voice_player.stop()
		_sample_voice_player.stream = null


## Log 履历语音重播（走 VOICE 通道，关闭 Log 时需调用 stop_log_voice）。
func replay_log_voice(voice_name: String, channel_id: int) -> bool:
	if _runtime == null or _voice_player == null:
		return false
	var norm := voice_name.strip_edges()
	if norm.is_empty():
		return false
	_voice_player.stop()
	_voice_player.stream = null
	var stream: AudioStreamOggVorbis = _runtime.call("load_audio_stream", "pcm", norm)
	if stream == null:
		return false
	stream.loop = false
	_last_voice_channel = channel_id
	var eff := float(_runtime.call("get_effective_voice_volume", channel_id))
	_voice_player.stream = stream
	_voice_player.volume_db = linear_vol_to_db(eff)
	_voice_player.stream_paused = _lifecycle_paused
	_voice_player.play()
	return true


func stop_log_voice() -> void:
	stop_voice()


## Extra BGM 鉴赏单播放器切歌（切歌前强制 stop 并释放旧 AudioStreamOggVorbis）。
func play_extra_bgm(bgm_name: String) -> bool:
	if _runtime == null or _bgm_player == null:
		return false
	var norm := bgm_name.strip_edges().to_lower()
	if norm.is_empty():
		return false
	if _bgm_tween != null and _bgm_tween.is_valid():
		_bgm_tween.kill()
		_bgm_tween = null
	_bgm_player.stop()
	_bgm_player.stream = null
	_bgm_name = ""
	var stream: AudioStreamOggVorbis = _runtime.call("load_audio_stream", "bgm", norm)
	if stream == null:
		return false
	stream.loop = true
	_bgm_name = norm
	_bgm_player.stream = stream
	_bgm_player.stream_paused = false
	_set_bgm_linear_step(0.9)
	_bgm_player.play()
	if _bgm_paused_for_movie or _lifecycle_paused:
		_bgm_player.stream_paused = true
	return true


func stop_extra_bgm() -> void:
	_handle_stop_bgm(0)


func get_current_bgm_name() -> String:
	return _bgm_name


func get_audio_debug_state() -> Dictionary:
	return {
		"bgm_name": _bgm_name,
		"bgm_playing": _bgm_player != null and _bgm_player.playing,
		"voice_playing": is_voice_playing(),
		"sysvoice_playing": _sysvoice_player != null and _sysvoice_player.playing,
		"last_sysvoice_asset": _last_sysvoice_asset,
		"last_sample_asset": _last_sample_asset,
	}


func pause_for_movie() -> void:
	_bgm_paused_for_movie = true
	if _bgm_player != null and _bgm_player.playing:
		_bgm_player.stream_paused = true
	stop_voice()


func resume_after_movie() -> void:
	_bgm_paused_for_movie = false
	if _bgm_player != null and _bgm_player.stream != null and not _lifecycle_paused:
		_bgm_player.stream_paused = false


func pause_all_for_lifecycle() -> void:
	_lifecycle_paused = true
	if _bgm_player != null and _bgm_player.playing:
		_bgm_player.stream_paused = true
	if _voice_player != null and _voice_player.playing:
		_voice_player.stream_paused = true
	if _sysvoice_player != null and _sysvoice_player.playing:
		_sysvoice_player.stream_paused = true
	if _sample_voice_player != null and _sample_voice_player.playing:
		_sample_voice_player.stream_paused = true
	for p in _se_players:
		if p.playing:
			p.stream_paused = true


func resume_all_from_lifecycle() -> void:
	_lifecycle_paused = false
	if _bgm_player != null and _bgm_player.stream != null and not _bgm_paused_for_movie:
		_bgm_player.stream_paused = false
	if _voice_player != null and _voice_player.stream != null:
		_voice_player.stream_paused = false
	if _sysvoice_player != null and _sysvoice_player.stream != null:
		_sysvoice_player.stream_paused = false
	if _sample_voice_player != null and _sample_voice_player.stream != null:
		_sample_voice_player.stream_paused = false
	for p in _se_players:
		if p.stream != null:
			p.stream_paused = false


func stop_all() -> void:
	_handle_stop_bgm(0)
	stop_voice()
	stop_sysvoice()
	stop_char_sample()
	_handle_stop_se(-1, 0)


func _exit_tree() -> void:
	stop_all()
