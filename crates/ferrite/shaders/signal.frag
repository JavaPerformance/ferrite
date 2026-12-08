#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "tv.glsl"
#include "pal.glsl"
// P1, the signal stage: one sample of the decoded picture in linear light,
// at signal resolution (`tv.sig.x` samples per framebuffer texel).
//
// RGB: the framebuffer's colours through the CRT's gamma; the tube draws
// the sharp edge between texels.
//
// PAL TV: the Spectrum's ULA makes a composite PAL signal in which colour
// (chroma) has far less bandwidth than brightness (luma). Each line is
// decoded as YUV with a narrow luma filter and a wide chroma filter
// (colour bleeds a couple of pixels into its neighbours), the PAL delay
// line averages the chroma with the previous line, and an optional RF
// stage adds noise and a faint ghost.
//
// With the modelled subcarrier (D7) composite.frag has encoded and decoded
// the signal at 4 samples per Spectrum pixel; this pass finishes it (the
// delay line, the hum bar, the TV's controls) at the tube's 8 samples.
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_color;

// The TV's brightness, contrast and colour controls, which act on the
// video before the tube; then the tube's gamma. At their defaults (0, 1,
// 1) the signal passes unchanged.
vec3 tube_light(vec3 c) {
    if (tv.ctl.z != 1.0) {
        // More saturation pushes pure colours below 0: clamp (pow of a
        // negative number is NaN, which spreads as black bars).
        c = clamp(mix(vec3(dot(c, vec3(0.299, 0.587, 0.114))), c, tv.ctl.z), 0.0, 1.0);
    }
    if (tv.ctl.x != 0.0 || tv.ctl.y != 1.0) {
        c = clamp(c * tv.ctl.y + tv.ctl.x, 0.0, 1.0);
    }
    return pow(c, vec3(tv.ctl.w));
}

vec3 fetch_yuv(int x, int row) {
    ivec2 p = clamp(ivec2(x, row), ivec2(0), ivec2(pc.sizes.xy) - 1);
    vec3 yuv = rgb2yuv(levels(texelFetch(u_tex, p, 0).rgb));
    if (tv.lev.y > 0.0) {
        yuv.x *= jail((float(p.x) + 0.5) * 352.0 / pc.sizes.x);
    }
    return yuv;
}

float hash(vec2 p) {
    p = fract(p * vec2(443.897, 441.423));
    p += dot(p, p.yx + 19.19);
    return fract((p.x + p.y) * p.x);
}

// The PAL decode at horizontal texel position x of line `row`.
vec3 pal_line(float x, int row) {
    float hs = pc.sizes.x / 352.0;
    float bleed = pc.crt2.z;
    float rf = pc.crt2.w;
    // Gaussian widths in texels: luma ~5 MHz, chroma ~1.3 MHz of a 7 MHz pixel clock.
    float sl = tv.dec.z * hs;
    float sc = max(1.15 * bleed, 0.05) * hs;
    int r = min(int(ceil(2.5 * max(sl, sc))), 12);
    float x0 = x - 0.5;
    int c0 = int(floor(x0));
    float y = 0.0, wy = 0.0, wc = 0.0;
    vec2 uv = vec2(0.0);
    for (int k = -r; k <= r + 1; k++) {
        int tx = c0 + k;
        float d = float(tx) - x0;
        vec3 a = fetch_yuv(tx, row);
        vec3 b = fetch_yuv(tx, row - 1);
        float wl = exp(-0.5 * (d / sl) * (d / sl));
        float wcc = exp(-0.5 * (d / sc) * (d / sc));
        y += a.x * wl;
        wy += wl;
        uv += (tv.dec.y > 0.5 ? 0.5 * (a.yz + b.yz) : a.yz) * wcc;
        wc += wcc;
    }
    y /= wy;
    uv /= wc;
    if (tv.lev.z != 0.0) {
        // Issue 1-2 colour bias: a tint, and Hanover bars without the delay line.
        uv += tv.lev.z * vec2(-0.08, tv.dec.y > 0.5 ? 0.0 : 0.04 * pal_switch(row));
    }
    if (rf > 0.0) {
        // A faint ghost a few pixels to the right, and snow.
        y += 0.10 * rf * fetch_yuv(int(floor(x0 - 5.0 * hs)), row).x;
        y += (hash(vec2(x * 0.37, float(row)) + tv.path.y * 0.013) - 0.5) * 0.10 * rf;
        y /= 1.0 + 0.05 * rf;
    }
    return tube_light(clamp(yuv2rgb(vec3(y, uv)), 0.0, 1.0));
}

// Decoded sample (Y, U, V) at `u` (composite samples) of line `row`:
// Catmull-Rom between the decoder's samples.
vec3 decoded(float u, int row) {
    float x = u - 0.5;
    float i = floor(x);
    float f = x - i;
    vec4 w = vec4(
        ((-0.5 * f + 1.0) * f - 0.5) * f,
        (1.5 * f - 2.5) * f * f + 1.0,
        ((-1.5 * f + 2.0) * f + 0.5) * f,
        (0.5 * f - 0.5) * f * f);
    ivec2 hi = ivec2(pc.sizes.z / 2.0 - 1.0, pc.sizes.w - 1.0);
    vec3 s = vec3(0.0);
    for (int k = 0; k < 4; k++) {
        ivec2 p = clamp(ivec2(int(i) - 1 + k, row), ivec2(0), hi);
        s += w[k] * texelFetch(u_halo, p, 0).rgb;
    }
    return s;
}

// The modelled subcarrier's last step (composite.frag decoded each line).
vec3 composite_finish(ivec2 o) {
    // 8 output samples per Spectrum pixel, 4 decoded ones.
    float u = (float(o.x) + 0.5) * 0.5;
    vec3 yuv = decoded(u, o.y);
    if (tv.dec.y > 0.5) {
        // PAL-D: the delay line averages the colour with the line above.
        yuv.yz = 0.5 * (yuv.yz + decoded(u, o.y - 1).yz);
    }
    if (tv.rf.w > 0.0) {
        // The mains hum bar, rolling slowly through the picture.
        yuv *= 1.0 - tv.rf.w * 0.5 * (0.5 + 0.5 * cos(TAU * (float(o.y) / 312.0 - tv.lev.x)));
    }
    return tube_light(clamp(yuv2rgb(yuv), 0.0, 1.0));
}

void main() {
    ivec2 o = ivec2(gl_FragCoord.xy);
    vec3 c;
    if (tv.path.x < 0.5) {
        c = levels(texelFetch(u_tex, o, 0).rgb);
        if (tv.lev.y > 0.0) {
            c *= jail((float(o.x) + 0.5) * 352.0 / pc.sizes.x);
        }
        c = tube_light(c);
    } else if (tv.comp.x > 0.5) {
        c = composite_finish(o);
    } else {
        c = pal_line((float(o.x) + 0.5) / tv.sig.x, o.y);
    }
    o_color = vec4(c, 1.0);
}
