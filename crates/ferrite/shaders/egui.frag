#version 450
// Gamma-space blending, as egui intends for non-sRGB targets.
layout(set = 0, binding = 0) uniform sampler2D u_tex;
layout(push_constant) uniform Params {
    vec2 screen_size;
    float srgb_target;
    float unused;
} pc;

layout(location = 0) in vec4 v_color;
layout(location = 1) in vec2 v_uv;
layout(location = 0) out vec4 o_color;

vec3 srgb_to_linear(vec3 c) {
    return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), c));
}

void main() {
    vec4 c = v_color * texture(u_tex, v_uv);
    if (pc.srgb_target > 0.5 && c.a > 0.0) {
        c.rgb = srgb_to_linear(c.rgb / c.a) * c.a;
    }
    o_color = c;
}
