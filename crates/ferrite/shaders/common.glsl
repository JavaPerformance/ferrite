// Shared by the display filters.
//
// The emulator image is a B8G8R8A8_UNORM texture holding the Spectrum's
// colours as they come out of the machine (gamma-encoded). The vertex shader
// draws one triangle covering the letterboxed viewport; v_uv runs 0..1 over
// that viewport and is mapped onto the visible (border-cropped) part of the
// texture.

layout(set = 0, binding = 0) uniform sampler2D u_tex;

layout(push_constant) uniform Params {
    vec4 src;     // xy: crop origin, zw: crop size (texels)
    vec4 sizes;   // xy: texture size (texels), zw: viewport size (pixels)
    vec4 origin;  // xy: viewport origin (pixels), z: flags (1 = sRGB target), w: frame counter
    vec4 crt;     // x: scanlines, y: mask strength, z: glow, w: curvature
    vec4 crt2;    // x: vignette, y: mask type (0 none, 1 grille, 2 slot, 3 shadow), z: PAL colour bleed, w: PAL RF
    vec4 motion;  // CRT.md 11.8 (motion.rs): x 0 off, 1 BFI, 2 rolling scan; y refresh (BFI: from the lit one); z refreshes per frame; w gain
} pc;

vec3 srgb_to_linear(vec3 c) {
    return mix(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), c));
}

vec3 linear_to_srgb(vec3 c) {
    return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c));
}

// Motion (unit D9, motion.rs): black frame insertion keeps one refresh of
// the frame's k; the rolling scan lights each row, in linear light L, for
// g x L x k refreshes from when the beam reaches it (and the rest of the
// previous frame's emission before that). Only the present shaders call
// this, and pc.motion is zero everywhere else (no change at all).
vec3 motion_out(vec3 c) {
    if (pc.motion.x < 0.5) {
        return c;
    }
    if (pc.motion.x < 1.5) {
        return pc.motion.y < 0.5 ? c : vec3(0.0);
    }
    float k = pc.motion.z;
    float y = clamp((gl_FragCoord.y - pc.origin.y) / pc.sizes.w, 0.0, 1.0);
    vec3 d = clamp(pc.motion.w * clamp(srgb_to_linear(c), 0.0, 1.0) * k, 0.0, k);
    float t0 = y * k;
    float a = pc.motion.y;
    vec3 now = max(min(vec3(t0) + d, vec3(a + 1.0)) - max(t0, a), vec3(0.0));
    vec3 before = max(min(vec3(t0 - k) + d, vec3(a + 1.0)) - max(t0 - k, a), vec3(0.0));
    return linear_to_srgb(now + before);
}

// The target stores what we write unchanged (UNORM) unless it is an sRGB
// format, which encodes on write: pre-decode so the result looks the same.
vec4 encode_output(vec3 c) {
    c = motion_out(c);
    if ((int(pc.origin.z) & 1) != 0) {
        c = srgb_to_linear(c);
    }
    return vec4(c, 1.0);
}

// Texel-space position of this fragment.
vec2 texel_pos(vec2 uv) {
    return pc.src.xy + uv * pc.src.zw;
}
