// The multipass display (CRT.md section 11): the parameters every pass
// reads, and the images. Included after common.glsl, whose binding 0
// (u_tex) is the newest raw frame (or, for Sharp and Smooth with frame
// history, the blended picture).
//
// Rates: the signal passes run at signal resolution, once per new
// emulated frame (or when a setting changes); the tube runs per present
// at output resolution.

layout(set = 0, binding = 1) uniform Tv {
    // x: samples per framebuffer texel in `vis`, yz: vis size,
    // w: horizontal reconstruction in the tube (0: one bilinear fetch of
    // the oversampled signal, 1: the sharp two-texel RGB edge).
    vec4 sig;
    // x: signal path (0: RGB, 1: PAL TV), y: emulated frame number (mod
    // 4096), z: PAL colour bleed, w: PAL RF.
    vec4 path;
    // x: flicker blending (0 off, 1 where pixels alternate, 2 always),
    // y: 1 = write `vis` gamma-encoded (Sharp and Smooth read it as a raw
    // frame), z: frames in the history (1-4; fewer after a jump),
    // w: raw texels to check on each side (the decoder spreads a pixel).
    vec4 hist;
    // xyz: per-channel decay of the persistence trail for this update,
    // w: persistence strength (0: off).
    vec4 persist;
    // The TV's controls: x brightness, y contrast, z saturation, w the
    // tube's gamma (2.4 unless a preset or the user sets another).
    vec4 ctl;
    // The phosphor mask v2 (CRT.md 11.7): x triads per picture height (0:
    // the older fixed 3-pixel mask), y layout (0 RGB, 1 BGR, 2 mono),
    // z policy (0 keep the mask, 1 keep the brightness), w damper wires.
    vec4 mask;
    // The beam: x, y width (sigma, lines) for dark and bright colours, z 1 =
    // integrated over each output pixel (even scanlines at any size).
    vec4 beam;
    // Light: x halation, y its radius (Spectrum pixels), z glow mode (1
    // spreads light, 0 adds it), w the raster's scale (raster bloom).
    vec4 light;
    // Geometry and room: x tube shape (1 cylindrical), y corner radius
    // (share of the picture's height), z overscan (share per side), w
    // ambient light on the glass.
    vec4 geom;
    // Convergence: x red and blue off the green beam (Spectrum pixels), y
    // more towards the edges.
    vec4 conv;
    // The PAL colour subcarrier (D7, `composite.rs`): x 1 = modelled (2:
    // and crawling, the 48K's free-running clocks), y
    // carrier cycles per Spectrum pixel, z carrier phase step per line,
    // w this frame's carrier phase (cycles).
    vec4 comp;
    // The decoder: x 1 = comb filter (else notch), y 1 = delay line
    // (PAL-D), z luma sigma (Spectrum pixels), w sharpness (peaking).
    vec4 dec;
    // Aerial: x noise, y ghost, z ghost delay (Spectrum pixels), w hum.
    vec4 rf;
    // Levels and faults: x the hum bar's phase, y jail bars (0 where the
    // model had none), z Issue 1-2 colour bias, w the non-bright level
    // (0: the palette's own).
    vec4 lev;
    // The decoder's kernel (composite.rs, `decoder_taps`): x taps on each
    // side; tap j (-x..x) at taps[j + 64]: x luma weight, y colour weight,
    // zw cos and sin of the carrier's advance over j samples.
    vec4 ker;
    vec4 taps[129];
} tv;

layout(set = 0, binding = 2) uniform sampler2D u_raw[4];   // raw frames, newest first
layout(set = 0, binding = 3) uniform sampler2D u_sig[3];   // decoded frames, newest first
layout(set = 0, binding = 4) uniform sampler2D u_trail;    // persistence and flicker state
layout(set = 0, binding = 5) uniform sampler2D u_vis;      // what the tube shows (linear light)
layout(set = 0, binding = 6) uniform sampler2D u_halo;     // halation (low resolution)
layout(set = 0, binding = 7) uniform sampler2D u_flick;    // flicker state per raw texel

const float CRT_GAMMA = 2.4;
