shader_type canvas_item;
// GLES3 (gl_compatibility) 严格兼容舞台转场着色器：
// - 禁用 dFdxFine / dFdyFine 与动态长度循环
// - 所有 sampler2D 显式声明 filter_linear，所有 uniform 附带默认值
// - mode: 0 = fade, 1 = wipe, 2 = rwipe, 3 = wipe2, 4 = rwmos (像素块马赛克)

uniform sampler2D old_tex : filter_linear;
uniform sampler2D mask_tex : filter_linear;
uniform sampler2D screen_tex : hint_screen_texture, filter_linear;

uniform int mode = 0;
uniform float progress : hint_range(0.0, 1.0) = 0.0;
uniform float softness : hint_range(0.001, 0.5) = 0.08;
uniform int has_mask = 0;
uniform float mosaic_max_blocks = 128.0;
uniform float mosaic_min_blocks = 12.0;

void fragment() {
	float p = clamp(progress, 0.0, 1.0);
	vec4 old_col = texture(old_tex, UV);
	vec4 new_col = texture(screen_tex, SCREEN_UV);

	if (mode == 0) {
		// 线性淡入淡出
		COLOR = mix(old_col, new_col, p);
	} else if (mode == 1 || mode == 2 || mode == 3) {
		// 灰度遮罩擦除：wipe / rwipe / wipe2
		float m = (has_mask == 1) ? texture(mask_tex, UV).r : UV.x;
		if (mode == 2) {
			m = 1.0 - m;
		}
		float edge_soft = (mode == 3) ? max(softness * 2.2, 0.14) : max(softness, 0.005);
		if (mode == 3) {
			// wipe2 双重柔边组合梯度
			m = clamp(m * 0.7 + (1.0 - UV.y) * 0.3, 0.0, 1.0);
		}
		float threshold = mix(-edge_soft, 1.0 + edge_soft, p);
		float reveal = 1.0 - smoothstep(threshold - edge_soft, threshold + edge_soft, m);
		COLOR = mix(old_col, new_col, reveal);
	} else {
		// rwmos：floor(UV * blocks) / blocks 像素块马赛克过渡（首尾帧保持清晰防跳变）
		if (p <= 0.001) {
			COLOR = old_col;
		} else if (p >= 0.999) {
			COLOR = new_col;
		} else {
			float bell = sin(p * 3.14159265);
			float blocks = max(mix(mosaic_max_blocks, mosaic_min_blocks, bell), 4.0);
			vec2 q_uv = (floor(UV * blocks) + vec2(0.5)) / blocks;
			vec2 q_suv = (floor(SCREEN_UV * blocks) + vec2(0.5)) / blocks;
			vec4 old_m = texture(old_tex, clamp(q_uv, vec2(0.0), vec2(1.0)));
			vec4 new_m = texture(screen_tex, clamp(q_suv, vec2(0.0), vec2(1.0)));
			float mix_t = smoothstep(0.18, 0.82, p);
			COLOR = mix(old_m, new_m, mix_t);
		}
	}
}
