// Shared by the PAL TV passes (signal.frag, composite.frag; CRT.md 11.3,
// unit D7). The CPU reference in src/video/composite.rs follows the same
// steps; change both together.

const float TAU = 6.28318531;
// The palette's non-bright level (0xD7).
const float NORMAL_LEVEL = 215.0 / 255.0;

vec3 rgb2yuv(vec3 c) {
    float y = dot(c, vec3(0.299, 0.587, 0.114));
    return vec3(y, 0.492 * (c.b - y), 0.877 * (c.r - y));
}

vec3 yuv2rgb(vec3 c) {
    return vec3(c.x + 1.140 * c.z, c.x - 0.395 * c.y - 0.581 * c.z, c.x + 2.032 * c.y);
}

// The ULA's levels: the non-bright level moved to `tv.lev.w` (0: the
// palette's own), black and bright kept; other values (ULAplus) on the
// same two straight segments.
vec3 levels(vec3 c) {
    float n = tv.lev.w;
    if (n <= 0.0) {
        return c;
    }
    vec3 lo = c * (n / NORMAL_LEVEL);
    vec3 hi = n + (c - NORMAL_LEVEL) * ((1.0 - n) / (1.0 - NORMAL_LEVEL));
    return mix(lo, hi, step(vec3(NORMAL_LEVEL), c));
}

// Jail bars: faint vertical bands every 8 Spectrum pixels (`t`), as a
// share of the level, so light colours show them most.
float jail(float t) {
    return 1.0 - tv.lev.y * 0.1 * (0.5 + 0.5 * cos(TAU * t / 8.0));
}

// erf, Abramowitz and Stegun 7.1.26 (error below 1.5e-7).
float erf1(float x) {
    float a = abs(x);
    float t = 1.0 / (1.0 + 0.3275911 * a);
    float poly = ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
    return sign(x) * (1.0 - poly * exp(-a * a));
}

// The PAL switch: the sign of V on line `row`.
float pal_switch(int row) {
    return (row & 1) == 0 ? 1.0 : -1.0;
}

// The subcarrier's phase (cycles) at the start of line `row`.
float line_phase(int row) {
    return fract(float(row) * tv.comp.z + tv.comp.w);
}
