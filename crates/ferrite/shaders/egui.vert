#version 450
// egui meshes: positions in points, premultiplied gamma-space colours.
layout(push_constant) uniform Params {
    vec2 screen_size;   // points
    float srgb_target;
    float unused;
} pc;

layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec4 a_color;

layout(location = 0) out vec4 v_color;
layout(location = 1) out vec2 v_uv;

void main() {
    gl_Position = vec4(2.0 * a_pos / pc.screen_size - 1.0, 0.0, 1.0);
    v_color = a_color;
    v_uv = a_uv;
}
