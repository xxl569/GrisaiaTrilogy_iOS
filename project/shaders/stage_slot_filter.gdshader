shader_type canvas_item;
// GLES3 (gl_compatibility) 舞台单槽位色调与滤镜着色器（tone + mode sepia/mono/negative）

uniform int color_mode = 0;
uniform vec3 tone_rgb = vec3(1.0, 1.0, 1.0);

varying vec4 v_modulate;

void vertex() {
	v_modulate = COLOR;
}

void fragment() {
	vec4 tex_col = texture(TEXTURE, UV);
	vec3 rgb = tex_col.rgb;

	if (color_mode == 1) {
		// Sepia 怀旧色调
		float lum = dot(rgb, vec3(0.299, 0.587, 0.114));
		rgb = vec3(lum * 1.15, lum * 0.95, lum * 0.72);
	} else if (color_mode == 2) {
		// Mono 灰度
		float lum = dot(rgb, vec3(0.299, 0.587, 0.114));
		rgb = vec3(lum, lum, lum);
	} else if (color_mode == 3) {
		// Negative 反相
		rgb = vec3(1.0) - rgb;
	}

	rgb = clamp(rgb * tone_rgb, vec3(0.0), vec3(1.0));
	COLOR = vec4(rgb * v_modulate.rgb, tex_col.a * v_modulate.a);
}
