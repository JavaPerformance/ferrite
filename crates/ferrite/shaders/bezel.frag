#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
// The bezel (CRT.md 11.10, video/bezel.rs), drawn over the cabinet area
// after the picture, premultiplied alpha. Our own procedural design: a
// rounded screen opening, an inward bevel that mirrors the picture
// (blurred more away from the edge), matte plastic with a top light and a
// little noise, a soft glare on the glass, and the picture's average
// colour as dim ambient light on the cabinet.
//
// pc.src, pc.sizes.xy: the picture's crop and texture size (as the
// present pass); pc.origin.xy, pc.sizes.zw: the picture's rectangle;
// pc.crt: the cabinet (x, y, w, h); pc.crt2: x style (1 portable, 2 TV,
// 3 monitor), y reflection, z glare, w ambient light.
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 o_color;

float sd_round_rect(vec2 p, vec2 half_size, float r) {
    vec2 q = abs(p) - half_size + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// The picture texture at a pixel position inside the picture.
vec3 picture(vec2 px) {
    vec2 f = clamp((px - pc.origin.xy) / pc.sizes.zw, 0.0, 1.0);
    return texture(u_tex, (pc.src.xy + f * pc.src.zw) / pc.sizes.xy).rgb;
}

float hash(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

void main() {
    int style = int(pc.crt2.x + 0.5);
    // Margin share of the cabinet's height, the opening's corner radius
    // (share of the opening's height), the bevel's share of the margin, and
    // the plastic's colour (display-encoded).
    float margin = style == 1 ? 0.09 : style == 2 ? 0.075 : 0.04;
    float radius = style == 1 ? 0.06 : style == 2 ? 0.04 : 0.02;
    float bevel_share = style == 1 ? 0.5 : style == 2 ? 0.4 : 0.6;
    vec3 base = style == 1 ? vec3(0.17, 0.17, 0.18) : style == 2 ? vec3(0.16, 0.11, 0.08) : vec3(0.56, 0.54, 0.49);

    vec2 p = gl_FragCoord.xy;
    vec2 cab0 = pc.crt.xy;
    vec2 cab = pc.crt.zw;
    vec2 c = pc.origin.xy + 0.5 * pc.sizes.zw;
    vec2 hs = 0.5 * pc.sizes.zw;
    float r = radius * pc.sizes.w;
    float d = sd_round_rect(p - c, hs, r);
    float bevel = max(margin * cab.y * bevel_share, 1.0);

    if (d < 0.0) {
        // The glass: a soft highlight, upper left, added to the picture.
        vec2 q = (p - c) / hs;
        float g = pc.crt2.z * 0.22 * exp(-(pow(q.x + 0.45, 2.0) / 0.16 + pow(q.y + 0.55, 2.0) / 0.035));
        vec3 add = vec3(g);
        if ((int(pc.origin.z) & 1) != 0) {
            add = srgb_to_linear(add);
        }
        o_color = vec4(add, 0.0);
        return;
    }

    // The outward normal of the opening (finite differences).
    vec2 n = normalize(vec2(
        sd_round_rect(p + vec2(1.0, 0.0) - c, hs, r) - sd_round_rect(p - vec2(1.0, 0.0) - c, hs, r),
        sd_round_rect(p + vec2(0.0, 1.0) - c, hs, r) - sd_round_rect(p - vec2(0.0, 1.0) - c, hs, r)) + 1e-6);

    // Ambient light: the picture's average colour (a 3x3 grid).
    vec3 avg = vec3(0.0);
    for (int j = 0; j < 3; j++) {
        for (int i = 0; i < 3; i++) {
            avg += picture(pc.origin.xy + (vec2(i, j) + 0.5) / 3.0 * pc.sizes.zw);
        }
    }
    avg /= 9.0;

    // Matte plastic, lit from above, with a little grain.
    float top = 1.0 - (p.y - cab0.y) / max(cab.y, 1.0);
    vec3 col = base * (0.9 + 0.18 * top) + (hash(floor(p)) - 0.5) * 0.015;
    col += avg * pc.crt2.w * 0.18;

    if (d < bevel) {
        // The bevel, sloping into the opening: darker, its lit side facing
        // up; it mirrors the picture across the nearest edge.
        float t = d / bevel;
        float facing = clamp(0.55 - 0.45 * n.y, 0.0, 1.0);
        col *= mix(0.55, 0.85, t) * (0.7 + 0.5 * facing);
        vec2 m = p - 2.0 * d * n;
        float blur = 1.0 + 0.35 * d;
        vec3 refl = picture(m);
        refl += picture(m + vec2(blur, 0.0)) + picture(m - vec2(blur, 0.0));
        refl += picture(m + vec2(0.0, blur)) + picture(m - vec2(0.0, blur));
        refl /= 5.0;
        float w = pc.crt2.y * 0.45 * pow(1.0 - t, 2.0);
        col = mix(col, refl, w);
        // A thin dark lip where the bevel meets the glass.
        col *= smoothstep(0.0, 2.0, d) * 0.6 + 0.4;
    }

    // Outside the cabinet's own rounded corners: the window's black.
    float dc = sd_round_rect(p - (cab0 + 0.5 * cab), 0.5 * cab, 0.03 * cab.y);
    col *= 1.0 - smoothstep(-1.0, 0.5, dc);

    if ((int(pc.origin.z) & 1) != 0) {
        col = srgb_to_linear(col);
    }
    o_color = vec4(col, 1.0);
}
