#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "tv.glsl"
// P2, history (CRT.md 11.4), at signal resolution: flicker blending and
// phosphor persistence over the last frames.
//
// Flicker blending uses the state P2a (detect.frag) keeps per raw texel:
// a sample blends when a texel within reach of the decoder (`tv.hist.w`
// texels each side, and the line above for PAL's delay line) flickers.
// Blending averages the decoded frames in linear light.
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_vis;
layout(location = 1) out vec4 o_trail;

void main() {
    ivec2 o = ivec2(gl_FragCoord.xy);
    vec3 s0 = texelFetch(u_sig[0], o, 0).rgb;
    vec4 trail = tv.hist.z >= 2.0 ? texelFetch(u_trail, o, 0) : vec4(0.0);
    int mode = int(tv.hist.x + 0.5);
    vec3 shown = s0;
    if (mode == 1) {
        int x = int((float(o.x) + 0.5) / tv.sig.x);
        int r = int(tv.hist.w + 0.5);
        ivec2 hi = ivec2(pc.sizes.xy) - 1;
        float age = 0.0, kind = 0.0;
        for (int dy = r > 0 ? -1 : 0; dy <= 0; dy++) {
            for (int dx = -r; dx <= r; dx++) {
                vec4 f = texelFetch(u_flick, clamp(ivec2(x + dx, o.y + dy), ivec2(0), hi), 0);
                if (f.x > age) {
                    age = f.x;
                    kind = f.y;
                }
            }
        }
        if (age > 0.0) {
            vec3 s1 = texelFetch(u_sig[1], o, 0).rgb;
            vec3 m = 0.5 * (s0 + s1);
            if (kind > 0.5 && tv.hist.z >= 3.0) {
                m = (s0 + s1 + texelFetch(u_sig[2], o, 0).rgb) / 3.0;
            }
            // Full for six frames after the last detection, then fading.
            shown = mix(s0, m, clamp(age * 4.0, 0.0, 1.0));
        } else if (tv.comp.x > 1.5 && tv.hist.z >= 2.0) {
            // The 48K's composite colour pattern inverts every frame (25 Hz).
            // The eye cannot follow colour that fast and sees its mean, as on
            // a tube: average the last two frames' colour, keep the newest
            // brightness (moving things stay sharp).
            vec3 s1 = texelFetch(u_sig[1], o, 0).rgb;
            const vec3 w = vec3(0.299, 0.587, 0.114);
            shown = max(0.5 * (s0 + s1) + 0.5 * (dot(s0, w) - dot(s1, w)), 0.0);
        }
    } else if (mode == 2 && tv.hist.z >= 2.0) {
        shown = 0.5 * (s0 + texelFetch(u_sig[1], o, 0).rgb);
    }

    // Persistence: the trail keeps the brightest recent light, decaying.
    vec3 t = max(shown, trail.rgb * tv.persist.xyz);
    vec3 vis = shown + tv.persist.w * max(t - shown, 0.0);
    o_trail = vec4(t, 1.0);
    if (tv.hist.y > 0.5) {
        vis = pow(clamp(vis, 0.0, 1.0), vec3(1.0 / CRT_GAMMA));
    }
    o_vis = vec4(vis, 1.0);
}
