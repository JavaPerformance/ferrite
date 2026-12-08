#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "tv.glsl"
// P5, the tube, per output pixel: each of the Spectrum's 296 lines is drawn
// as a Gaussian electron beam whose width grows with brightness (bright
// lines bloom into the dark gap), a phosphor mask in output pixels, a soft
// glow, and optional screen curvature and vignette. It reads the decoded
// picture (`u_vis`, linear light) that the signal passes made. Light is
// mixed in linear space (CRT gamma 2.4 in, display gamma 2.2 out).
// Scanlines and mask fade out when there are too few output pixels per
// line for them (no moire in small windows).
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_color;

vec3 fetch_vis(ivec2 p) {
    p = clamp(p, ivec2(0), ivec2(tv.sig.yz) - 1);
    return texelFetch(u_vis, p, 0).rgb;
}

// Line `row` at horizontal texel position x (framebuffer texels).
vec3 line_color(float x, int row) {
    if (tv.sig.w > 0.5) {
        // The two nearest texels with a steep (about 0.4 texel) transition,
        // like the beam of a sharp RGB monitor.
        float xs = x - 0.5;
        float x0 = floor(xs);
        float f = smoothstep(0.3, 0.7, xs - x0);
        return mix(fetch_vis(ivec2(int(x0), row)), fetch_vis(ivec2(int(x0) + 1, row)), f);
    }
    // The signal is band-limited and oversampled: one bilinear fetch.
    vec2 uv = vec2(x * tv.sig.x / tv.sig.y, (float(row) + 0.5) / tv.sig.z);
    return textureLod(u_vis, uv, 0.0).rgb;
}

#include "crt_main.glsl"
