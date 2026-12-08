#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "tv.glsl"
// P2a, flicker detection (CRT.md 11.4), once per raw texel, on the raw
// frames: exact palette colours, so decoding cannot fool it.
//
// A texel flickers when it changed since the last frame and the picture
// around it (3x3 texels) repeats with period two over the last four
// frames (A-B-A-B), or with period three (the frame three back equals
// this one, and the two between differ from it and from each other). The
// neighbourhood test tells GigaScreen and colour-cycling pictures, which
// stand still, from fine detail moving past.
//
// Output: x = age (1 at a detection, falling by 1/8 per frame, so
// blending does not pop on and off as sprites move), y = 1 for a
// three-frame cycle.
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_state;

bool same(vec3 a, vec3 b) {
    return all(lessThan(abs(a - b), vec3(0.5 / 255.0)));
}

void main() {
    ivec2 o = ivec2(gl_FragCoord.xy);
    vec4 state = tv.hist.z >= 2.0 ? texelFetch(u_flick, o, 0) : vec4(0.0);
    int found = 0;
    if (tv.hist.z >= 4.0) {
        ivec2 hi = ivec2(pc.sizes.xy) - 1;
        vec3 a0 = texelFetch(u_raw[0], o, 0).rgb;
        vec3 b0 = texelFetch(u_raw[1], o, 0).rgb;
        vec3 c0 = texelFetch(u_raw[2], o, 0).rgb;
        if (!same(a0, b0)) {
            bool two = true;
            bool three = !same(a0, c0) && !same(b0, c0);
            for (int dy = -1; dy <= 1; dy++) {
                for (int dx = -1; dx <= 1; dx++) {
                    ivec2 p = clamp(o + ivec2(dx, dy), ivec2(0), hi);
                    vec3 a = texelFetch(u_raw[0], p, 0).rgb;
                    vec3 b = texelFetch(u_raw[1], p, 0).rgb;
                    vec3 c = texelFetch(u_raw[2], p, 0).rgb;
                    vec3 d = texelFetch(u_raw[3], p, 0).rgb;
                    two = two && same(a, c) && same(b, d);
                    three = three && same(a, d);
                }
            }
            found = two ? 1 : three ? 2 : 0;
        }
    }
    if (found > 0) {
        state = vec4(1.0, float(found - 1), 0.0, 1.0);
    } else {
        state.x = max(state.x - 0.125, 0.0);
    }
    o_state = state;
}
