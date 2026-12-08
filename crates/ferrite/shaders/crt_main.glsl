// The CRT tube shared by the CRT and PAL TV filters. The including shader
// defines `vec3 line_color(float x, int row)`: the linear-light colour of
// Spectrum line `row` at horizontal texel position `x`.

const float IN_GAMMA = 2.4;
const float OUT_GAMMA = 2.2;

// Texels per Spectrum pixel horizontally (2 on the Timex TC2048's 704-wide
// framebuffer).
float hscale() {
    return pc.sizes.x / 352.0;
}

// Beam intensity at distance d (in lines) from its centre; normalised so a
// flat field keeps its average brightness whatever the width.
vec3 beam_sigma(vec3 c) {
    return mix(vec3(tv.beam.x), vec3(tv.beam.y), sqrt(c));
}

vec3 beam(float d, vec3 c) {
    vec3 sigma = beam_sigma(c);
    vec3 x = d / sigma;
    return exp(-0.5 * x * x) / (sigma * 2.5066283);
}

// erf, Abramowitz and Stegun 7.1.26 (error below 1.5e-7).
vec3 erf3(vec3 x) {
    vec3 a = abs(x);
    vec3 t = 1.0 / (1.0 + 0.3275911 * a);
    vec3 poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
    return sign(x) * (1.0 - poly * exp(-a * a));
}

// The beam's mean over an output pixel `h` lines high whose centre is `d`
// lines from the beam's: the Gaussian integrated over the pixel's
// footprint, so every scanline carries the same light at any scale.
vec3 beam_area(float d, float h, vec3 c) {
    vec3 k = 1.0 / (beam_sigma(c) * 1.41421356);
    return 0.5 * (erf3((d + 0.5 * h) * k) - erf3((d - 0.5 * h) * k)) / h;
}

vec3 phosphor_mask(vec2 px, float dark, int type, out float average) {
    vec3 m = vec3(1.0);
    average = 1.0;
    if (type == 1 || type == 2) {
        // Aperture grille: R, G, B stripes (slot mask: plus staggered gaps).
        float p = mod(floor(px.x), 3.0);
        m = p < 1.0 ? vec3(1.0, dark, dark) : p < 2.0 ? vec3(dark, 1.0, dark) : vec3(dark, dark, 1.0);
        average = (1.0 + 2.0 * dark) / 3.0;
        if (type == 2) {
            float column = floor(px.x / 3.0);
            float row = mod(floor(px.y) + mod(column, 2.0) * 2.0, 4.0);
            if (row < 1.0) {
                m *= dark;
            }
            average *= (3.0 + dark) / 4.0;
        }
    } else if (type == 3) {
        // Shadow mask: triads offset on every line.
        float x = fract((floor(px.x) + floor(px.y) * 3.0) / 6.0);
        m = vec3(dark);
        if (x < 0.333) m.r = 1.0; else if (x < 0.666) m.g = 1.0; else m.b = 1.0;
        average = (1.0 + 2.0 * dark) / 3.0;
    }
    return m;
}

// Mask v2 (CRT.md 11.7), `p` output pixels per triad. Each primary lights
// n = round(p / 3) neighbouring pixel columns (at least one), starting
// s = max(1, floor(p / 3)) columns after the previous primary's start and
// wrapping round the period, so the lit subpixels of the user's panel
// spread as evenly as the period allows: 2 gives magenta, green; 3 R, G,
// B; 4 R, G, B, black; 5 R, R+G, G+B, B, black; 6 R, R, G, G, B, B.
//
// Slot and shadow masks also have rows. They follow the raster, one row
// per scanline (`ly`: this pixel's position in lines, `h`: its height in
// lines), area-sampled: a vertical period of their own in output pixels
// beats against the scanlines (bands of 1.7 % at 1440p with the period
// 11.7 first proposed). Slot gaps fall between lines on even triads and
// across line centres on odd ones; shadow-mask dot rows shift by half a
// triad on odd lines. `average` is each channel's mean over the pattern.
float gap_cover(float ly, float h, float centre_offset, float g) {
    float c = floor(ly - centre_offset + 0.5) + centre_offset;
    float lo = max(ly - 0.5 * h, c - 0.5 * g);
    float hi = min(ly + 0.5 * h, c + 0.5 * g);
    return clamp((hi - lo) / h, 0.0, 1.0);
}

vec3 mask_v2(vec2 px, float ly, float h, float dark, int type, float period, int order, out float average) {
    // Integer arithmetic: a float mod by 3 returns 3 for some multiples of
    // 3 on real GPUs (x * (1/3) rounds below), which drops a primary.
    int p = int(period);
    int x = int(floor(px.x));
    if (type == 3) {
        // Shadow mask: dot rows, every other line shifted by half a triad.
        x += (int(floor(ly)) & 1) * (p / 2);
    }
    int i = ((x % p) + p) % p;
    vec3 m;
    if (order == 2) {
        // Mono: white columns, for panels a colour mask cannot line up with.
        int lit = max(1, (p + 1) / 2);
        m = vec3(i < lit ? 1.0 : dark);
        average = (float(lit) + float(p - lit) * dark) / float(p);
    } else {
        int n = max(1, (p + 1) / 3);
        int s = max(1, p / 3);
        vec3 on = vec3(i < n ? 1.0 : 0.0, (i - s + p) % p < n ? 1.0 : 0.0, (i - 2 * s + 2 * p) % p < n ? 1.0 : 0.0);
        if (order == 1) {
            on = on.bgr;
        }
        m = mix(vec3(dark), vec3(1.0), on);
        average = (float(n) + float(p - n) * dark) / float(p);
    }
    const float GAP = 0.25;
    if (type == 2) {
        float odd = float((((x - i) / p) & 1));
        m *= 1.0 - (1.0 - dark) * gap_cover(ly, h, 0.5 * odd, GAP);
        average *= 1.0 - (1.0 - dark) * GAP;
    } else if (type == 3) {
        m *= 1.0 - 0.5 * (1.0 - dark) * gap_cover(ly, h, 0.0, GAP);
        average *= 1.0 - 0.5 * (1.0 - dark) * GAP;
    }
    return m;
}

// Output pixels per triad for `tvl` triads per picture height (at least
// 2; `video::mask_period` is the same rule for the menus).
float mask_period(float tvl) {
    return max(2.0, floor(pc.sizes.w / tvl + 0.5));
}

// Shade of the aperture grille's damper wires on output row `y`: one wire
// two thirds down, or two at a third and two thirds.
float damper_shade(float y) {
    int wires = int(tv.mask.w + 0.5);
    float w = max(1.0, pc.sizes.w / 1080.0);
    float shade = 0.0;
    for (int k = 0; k < wires; k++) {
        float at = wires == 1 ? 2.0 / 3.0 : float(k + 1) / 3.0;
        float yc = pc.origin.y + at * pc.sizes.w;
        float cover = clamp(min(y + 0.5, yc + 0.5 * w) - max(y - 0.5, yc - 0.5 * w), 0.0, 1.0);
        shade = max(shade, cover);
    }
    return shade;
}

// The tube's curvature: spherical bows every edge; cylindrical (curved
// left to right only, flat top to bottom) keeps the sides straight and
// bows the top and bottom.
vec2 warp(vec2 uv, float k, bool cylindrical) {
    vec2 c = uv * 2.0 - 1.0;
    c *= vec2(cylindrical ? 1.0 : 1.0 + c.y * c.y * (k / 32.0), 1.0 + c.x * c.x * (k / 24.0));
    return c * 0.5 + 0.5;
}

// The beam's light at raster position `texel` (before the mask): the two
// nearest lines (four with the integrated beam), faded to flat in small
// windows.
vec3 raster(vec2 texel, float lines_px, float scan, bool even) {
    float y = texel.y - 0.5;
    float row0 = floor(y);
    float dy = y - row0;
    vec3 c0 = line_color(texel.x, int(row0));
    vec3 c1 = line_color(texel.x, int(row0) + 1);
    vec3 lines;
    if (even) {
        // Integrated over the pixel, with the lines on either side too
        // (their tails reach a tall pixel).
        float h = 1.0 / lines_px;
        vec3 cm = line_color(texel.x, int(row0) - 1);
        vec3 c2 = line_color(texel.x, int(row0) + 2);
        lines = cm * beam_area(dy + 1.0, h, cm) + c0 * beam_area(dy, h, c0) + c1 * beam_area(1.0 - dy, h, c1)
            + c2 * beam_area(2.0 - dy, h, c2);
    } else {
        lines = c0 * beam(dy, c0) + c1 * beam(1.0 - dy, c1);
    }
    vec3 flat_ = mix(c0, c1, smoothstep(0.35, 0.65, dy));
    return mix(flat_, lines, scan);
}

void main() {
    // `uv` starts as the tube's face: its curved outline and corners stay
    // visible whatever the raster does inside it.
    vec2 uv = v_uv;
    float curvature = pc.crt.w;
    float edge = 1.0;
    if (curvature > 0.0) {
        uv = warp(uv, curvature, tv.geom.x > 0.5);
        // Rounded corners, antialiased over about one pixel.
        vec2 d = min(uv, 1.0 - uv) * pc.sizes.zw;
        float r = tv.geom.y * min(pc.sizes.z, pc.sizes.w);
        vec2 q = max(vec2(r) - d, 0.0);
        edge = clamp(r - length(q) + 0.5, 0.0, 1.0);
        if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
            edge = 0.0;
        }
    }
    vec2 face = uv;
    if (tv.geom.z > 0.0 || tv.light.w != 1.0) {
        // The raster inside the face: overscan hides its edges behind the
        // frame; raster bloom draws it slightly larger when bright.
        uv = 0.5 + (uv - 0.5) * (1.0 - 2.0 * tv.geom.z) / tv.light.w;
    }

    vec2 texel = texel_pos(uv);
    float lines_px = pc.sizes.w / pc.src.w;     // output pixels per Spectrum line
    bool even = tv.beam.z > 0.5;
    float scan = pc.crt.x * (even ? smoothstep(0.75, 1.25, lines_px) : smoothstep(1.5, 2.5, lines_px));
    float mask_strength = pc.crt.y * smoothstep(2.0, 3.0, pc.sizes.z / pc.src.z);

    vec3 col = raster(texel, lines_px, scan, even);
    if (tv.conv.x != 0.0 || tv.conv.y != 0.0) {
        // Convergence: red and blue land off the green beam, by a fixed
        // amount and more towards the edges (outwards, with the square of
        // the distance from the centre). In Spectrum pixels.
        vec2 c = face * 2.0 - 1.0;
        vec2 off = tv.conv.x * vec2(1.0, 0.0) + tv.conv.y * c * length(c);
        vec2 step_ = vec2(hscale(), 1.0);
        col.r = raster(texel + off * step_, lines_px, scan, even).r;
        col.b = raster(texel - off * step_, lines_px, scan, even).b;
    }

    float avg;
    int mask_type = int(pc.crt2.y);
    vec3 m;
    if (tv.mask.x > 0.0 && mask_type > 0) {
        float p = mask_period(tv.mask.x);
        // At the 2-pixel floor, fade out in small windows (as the older mask).
        float strength = pc.crt.y * (p > 2.0 ? 1.0 : smoothstep(1.5, 2.5, pc.sizes.z / pc.src.z));
        vec2 mp = gl_FragCoord.xy - pc.origin.xy;
        m = mask_v2(mp, texel.y, 1.0 / lines_px, 1.0 - strength, mask_type, p, int(tv.mask.y + 0.5), avg);
    } else {
        m = phosphor_mask(gl_FragCoord.xy - pc.origin.xy, 1.0 - mask_strength, mask_type, avg);
    }
    vec3 f = m / avg;
    if (tv.mask.z > 0.5) {
        // Keep the brightness: the mask fades where its lit columns would
        // clip, so a bright area keeps its level (the mean of f is 1).
        float g = 1.0 / avg;
        float t = clamp((max(col.r, max(col.g, col.b)) * g - 1.0) / max(g - 1.0, 1e-4), 0.0, 1.0);
        f = mix(f, vec3(1.0), t);
    }
    col *= f;
    // The damper wires' shadow, applied to the final light so that bright
    // (clipped) areas show it too.
    float wire = 1.0;
    if (tv.mask.w > 0.0 && mask_type == 1) {
        wire = 1.0 - 0.35 * damper_shade(gl_FragCoord.y);
    }

    // Glow: light scattered in the glass. Spread: moved from bright areas
    // into their surroundings (energy kept); add: a wide blur added on top
    // (the older glow).
    float glow = pc.crt.z;
    if (glow > 0.0 && tv.light.z > 0.5) {
        vec2 inv = 1.0 / pc.sizes.xy;
        vec3 g = vec3(0.0);
        for (int j = -1; j <= 1; j++) {
            for (int i = -1; i <= 1; i++) {
                float w = (i == 0 ? 2.0 : 1.0) * (j == 0 ? 2.0 : 1.0);
                g += w * textureLod(u_vis, (texel + vec2(float(i) * hscale(), float(j)) * 1.25) * inv, 0.0).rgb;
            }
        }
        col = mix(col, g / 16.0, glow);
    } else if (glow > 0.0) {
        vec2 inv = 1.0 / pc.sizes.xy;
        vec3 g = vec3(0.0);
        for (int j = -1; j <= 1; j++) {
            for (int i = -1; i <= 1; i++) {
                float w = (i == 0 ? 2.0 : 1.0) * (j == 0 ? 2.0 : 1.0);
                vec3 s = texture(u_tex, (texel + vec2(float(i) * hscale(), float(j)) * 1.75) * inv).rgb;
                g += w * pow(s, vec3(IN_GAMMA));
            }
        }
        col += glow * g / 16.0;
    }

    if (tv.light.x > 0.0) {
        // Halation: light scattered inside the faceplate (P3).
        col += tv.light.x * textureLod(u_halo, texel / pc.sizes.xy, 0.0).rgb;
    }

    float vignette = pc.crt2.x;
    if (vignette > 0.0) {
        float v = 16.0 * face.x * face.y * (1.0 - face.x) * (1.0 - face.y);
        col *= mix(1.0, pow(clamp(v, 0.0, 1.0), 0.3), vignette);
    }

    col = pow(clamp(col, 0.0, 1.0) * wire, vec3(1.0 / OUT_GAMMA));
    if (tv.geom.w > 0.0) {
        // Room light on the glass, added in display space: a black screen
        // shows `ambient` of white (what the eye sees of the reflection),
        // brighter colours proportionally less.
        col += tv.geom.w * (1.0 - col);
    }
    col *= edge;
    o_color = encode_output(col);
}
