#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
// Sharp bilinear: nearest neighbour inside each texel, a one-pixel linear
// blend at the texel edges. Identical to nearest at integer scales, without
// the uneven pixel widths of nearest at other scales.
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_color;

void main() {
    vec2 texel = texel_pos(v_uv);
    vec2 scale = max(pc.sizes.zw / pc.src.zw, vec2(1.0));   // pixels per texel
    vec2 base = floor(texel);
    vec2 d = fract(texel) - 0.5;
    vec2 region = 0.5 - 0.5 / scale;
    vec2 f = (d - clamp(d, -region, region)) * scale + 0.5;
    o_color = encode_output(texture(u_tex, (base + f) / pc.sizes.xy).rgb);
}
