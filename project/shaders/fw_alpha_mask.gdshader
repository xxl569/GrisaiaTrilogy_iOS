shader_type canvas_item;

// 对话框左侧头像 `fw` 极简 2 纹理 GLES3 Alpha 遮罩着色器（纯乘法，零额外 RenderTarget 开销）。
// 将头像主图及眼眨/口型子贴片的局部像素坐标映射至 `fpl` (231x251) 空间，采样 `sys_mwnd_fmask.hg3#0` 的 Alpha 通道。
uniform sampler2D mask_tex : hint_default_white, filter_linear, repeat_disable;
uniform int has_mask = 0;
uniform vec2 fpl_size = vec2(231.0, 251.0);
uniform vec2 sprite_offset = vec2(0.0, 0.0);
uniform vec2 sprite_size = vec2(231.0, 251.0);
uniform int color_mode = 0; // 0=normal, 1=sepia, 2=mono, 3=negative
uniform vec3 tone_rgb = vec3(1.0, 1.0, 1.0);

void fragment() {
	vec4 src = texture(TEXTURE, UV) * COLOR;
	if (has_mask != 0) {
		vec2 mask_uv = (sprite_offset + UV * sprite_size) / max(fpl_size, vec2(1.0));
		if (mask_uv.x < 0.0 || mask_uv.x > 1.0 || mask_uv.y < 0.0 || mask_uv.y > 1.0) {
			src.a = 0.0;
		} else {
			float m_alpha = texture(mask_tex, mask_uv).a;
			src.a *= m_alpha;
		}
	}
	vec3 rgb = src.rgb;
	if (color_mode == 1) {
		float g = dot(rgb, vec3(0.299, 0.587, 0.114));
		rgb = vec3(min(g * 1.15, 1.0), min(g * 0.96, 1.0), min(g * 0.72, 1.0));
	} else if (color_mode == 2) {
		float g = dot(rgb, vec3(0.299, 0.587, 0.114));
		rgb = vec3(g);
	} else if (color_mode == 3) {
		rgb = vec3(1.0) - rgb;
	}
	rgb = clamp(rgb * tone_rgb, vec3(0.0), vec3(1.0));
	COLOR = vec4(rgb, src.a);
}
