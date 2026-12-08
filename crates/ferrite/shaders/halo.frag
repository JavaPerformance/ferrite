#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "tv.glsl"
// P3, halation (CRT.md 11.5): light scattered inside the faceplate, at
// half the framebuffer's size. Pass 0 (`pc.origin.x` 0) reduces `vis` 2x
// (one bilinear fetch between four Spectrum pixels) while blurring
// horizontally; pass 1 blurs that vertically. A Gaussian with sigma
// `tv.light.y` Spectrum pixels, at most 13 taps per direction.
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_color;

void main() {
    vec2 p = gl_FragCoord.xy;
    vec2 size = pc.sizes.zw;
    float sigma = max(0.5 * tv.light.y, 0.5);
    int r = min(int(ceil(2.0 * sigma)), 6);
    bool across = pc.origin.x < 0.5;
    vec2 step_ = across ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
    vec3 acc = vec3(0.0);
    float wsum = 0.0;
    for (int k = -r; k <= r; k++) {
        float w = exp(-0.5 * float(k * k) / (sigma * sigma));
        vec2 uv = (p + float(k) * step_) / size;
        vec3 s = across ? textureLod(u_vis, uv, 0.0).rgb : textureLod(u_halo, uv, 0.0).rgb;
        acc += w * s;
        wsum += w;
    }
    o_color = vec4(acc / wsum, 1.0);
}
