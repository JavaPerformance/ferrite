#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "tv.glsl"
#include "pal.glsl"
// The PAL signal with a modelled colour subcarrier (CRT.md 11.3, unit D7),
// at 4 samples per Spectrum pixel, in two passes (`pc.origin.x`):
//
// 0, encode: the ULA's luma plus U and V quadrature-modulated on the
//    subcarrier, whose phase follows the machine's clocks (`tv.comp`;
//    the 48K's crawls, the 128K's stands still); with the aerial, a ghost
//    and band-limited snow.
// 1, decode, per line: luma through a notch at the subcarrier, or a comb
//    with the line two above; colour multiplied by the regenerated carrier
//    and low-passed. Cross-colour on fine dither and dot crawl are not
//    drawn: they come out of the modulation and its imperfect separation.
//
// signal.frag then applies the delay line and the TV's controls. The
// encoder reads u_tex (the raw frame); the decoder reads the encoded
// signal through u_halo.
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_color;

uint pcg(uint v) {
    uint s = v * 747796405u + 2891336453u;
    uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

// Snow: white noise at two knots per Spectrum pixel, interpolated, so it
// streaks along the line like real aerial noise.
float snow(float t, int row) {
    float u = t * 2.0;
    float i = floor(u);
    float f = u - i;
    uint k = pcg(uint(row) ^ pcg(uint(tv.path.y)));
    float a = float(pcg(k + uint(int(i) + 64))) / 4294967296.0;
    float b = float(pcg(k + uint(int(i) + 65))) / 4294967296.0;
    return mix(a, b, f * f * (3.0 - 2.0 * f)) - 0.5;
}

vec3 ula_yuv(int x, int row) {
    ivec2 p = clamp(ivec2(x, row), ivec2(0), ivec2(pc.sizes.xy) - 1);
    return rgb2yuv(levels(texelFetch(u_tex, p, 0).rgb));
}

// The encoder's colour bandwidth: U and V low-passed to about 1.3 MHz
// (sigma in Spectrum pixels) before modulation, so colours that alternate
// every pixel mix instead of spilling into the brightness.
const float UV_SIGMA = 0.71;

// The ULA's composite signal at `t` Spectrum pixels into line `row`.
float ula(float t, int row) {
    float hs = pc.sizes.x / 352.0;
    int x = int(floor(t * hs));
    vec3 yuv = ula_yuv(x, row);
    // U and V: each texel weighted by the Gaussian's area over it.
    int r = int(ceil(2.5 * UV_SIGMA * hs));
    vec2 uv = vec2(0.0);
    float sum = 0.0;
    float k = 1.0 / (UV_SIGMA * 1.41421356);
    for (int j = x - r; j <= x + r; j++) {
        float w = 0.5 * (erf1((float(j + 1) / hs - t) * k) - erf1((float(j) / hs - t) * k));
        uv += w * ula_yuv(j, row).yz;
        sum += w;
    }
    yuv.yz = uv / sum;
    float ph = TAU * fract(line_phase(row) + t * tv.comp.y);
    float sp = sin(ph);
    float cp = cos(ph);
    // Issue 1-2 colour bias: a carrier leak at a fixed phase (a steady
    // tint with the delay line, Hanover bars without).
    float leak = tv.lev.z * (-0.08 * sp + 0.04 * cp);
    return yuv.x * jail(t) + yuv.y * sp + pal_switch(row) * yuv.z * cp + leak;
}

// Encoded sample `i` of line `row`; blanking (0) outside the line.
float comp_at(int i, int row) {
    if (i < 0 || i >= int(pc.sizes.z)) {
        return 0.0;
    }
    return texelFetch(u_halo, ivec2(i, clamp(row, 0, int(pc.sizes.w) - 1)), 0).r;
}

void main() {
    ivec2 o = ivec2(gl_FragCoord.xy);
    if (pc.origin.x < 0.5) {
        float t = (float(o.x) + 0.5) * 0.25;
        float v = ula(t, o.y);
        if (tv.rf.y > 0.0) {
            // A ghost: a delayed copy (its colour shifts with the carrier's phase).
            v = (v + tv.rf.y * ula(t - tv.rf.z, o.y)) / (1.0 + tv.rf.y);
        }
        if (tv.rf.x > 0.0) {
            v += tv.rf.x * 0.2 * snow(t, o.y);
        }
        o_color = vec4(v, 0.0, 0.0, 1.0);
        return;
    }

    // The kernels (notch or comb, low-pass and peaking; the colour
    // low-pass) come from the CPU: composite.rs `decoder_taps`.
    int row = o.y;
    bool comb = tv.dec.x > 0.5;
    int n = int(tv.ker.x);
    float a = TAU * fract(line_phase(row) + (float(o.x) + 0.5) * 0.25 * tv.comp.y);
    float sa = sin(a);
    float ca = cos(a);
    float y = 0.0;
    vec2 uv = vec2(0.0);
    for (int j = -n; j <= n; j++) {
        vec4 k = tv.taps[j + 64];
        float c = comp_at(o.x + j, row);
        float yv = c;
        float ch = c;
        if (comb) {
            float c2 = comp_at(o.x + j, row - 2);
            yv = 0.5 * (c + c2);
            ch = 0.5 * (c - c2);
        }
        y += k.x * yv;
        // The regenerated carrier at the tap: sin and cos of a + j steps.
        uv += ch * k.y * vec2(sa * k.z + ca * k.w, ca * k.z - sa * k.w);
    }
    uv.y *= pal_switch(row);
    o_color = vec4(y, uv, 1.0);
}
