#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
// Nearest neighbour: sample the centre of the texel under the fragment.
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_color;

void main() {
    vec2 t = (floor(texel_pos(v_uv)) + 0.5) / pc.sizes.xy;
    o_color = encode_output(texture(u_tex, t).rgb);
}
