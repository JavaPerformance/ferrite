# CRT and TV display simulation: research and a proposal for Ferrite

Research and design only (2026-12-07). Nothing here is built, and no plan
file was changed. The brief asked for a candidate S stage; `UPLAN.md`
(added the same day) already reserves **U4, "Display: TV/CRT presets and
new shader features"** for this work. The units in section 12 fit either
place, and the user decides.

Rules this document follows: every technique is described in our own
words, with short formulas at most. No code or artwork from any other
project is copied, and preset names carry no trademarks. Facts found on
the web carry a reference number (section 13). Statements that are our
own arithmetic or inference say so. "Unverified" marks anything no
primary source confirmed.

Contents:

0. Summary: the ten most valuable additions
1. Ferrite's display today
2. Survey of shader families
3. Composite, RF and PAL, and what a real Spectrum looked like
4. Motion and timing
5. HDR and brightness
6. Display resolution and masks
7. Presentation: bezel, reflections, glare
8. Other emulators and modern hardware
9. Gap analysis
10. Presets
11. Design
12. Implementation plan
13. References

---

## 0. Summary: the ten most valuable additions

Ranked by visible benefit divided by cost. GPU costs are estimates for a
**reference integrated GPU** (Intel Iris Xe or AMD Radeon 680M class) and
are per emulated frame (20 ms) unless marked per refresh. Section 11.11
explains how they were estimated. Unit D0 measures them before anything
ships.

| # | Addition | What the user sees | GPU cost, 1080p / 4K | Effort |
|---|---|---|---|---|
| 1 | **Flicker blending** (Off / Auto / Always) for GigaScreen, 3-colour tricks and 25 Hz sprite flicker. Done in linear light, from a 2-3 frame history. | The mixed colours the artist intended, steady instead of strobing. On a 60 Hz LCD the raw alternation beats irregularly, which is worse than either the CRT's even 25 Hz flicker or a blend. Closes the known gap. | < 0.05 ms at both resolutions; the work is at source resolution | S |
| 2 | **Presets:** seven period displays plus an upscaler look, one click each (section 10) | A good, period-correct look without learning twenty sliders | 0 | S |
| 3 | **Resolution-aware phosphor mask:** a TVL setting, a pattern chosen per output pixel pitch (2-pixel magenta/green at 1080p, RGB/RGBX/slot at 4K), panel subpixel layout (RGB, BGR, or mono for OLED) | No moiré or colour casts; slot and shadow masks that look like the real thing at 4K; correct on BGR and OLED panels | about the same as today | S-M |
| 4 | **PAL TV v2:** decode once per frame at signal rate, with a modelled colour subcarrier and per-model clocks | Real composite artefacts: rainbow cross-colour on 1-pixel dithers, dot crawl on the 48K, static patterns on the 128K. The PAL filter gets *cheaper* at 4K. | 0.2-0.4 ms; today's per-pixel decode is an estimated 2-3 ms at 1080p and 7-12 ms at 4K | M-L |
| 5 | **Halation and glow v2:** a wide, low-resolution blur in linear light, plus a mask brightness policy | The glowing, bright look of a tube; restores most of the light the mask removes in SDR | < 0.1 ms | S |
| 6 | **50 Hz on 60/120/144 Hz screens:** VRR-aware presentation and an optional judder blend | Smooth scrolling on VRR screens; a choice between judder and slight blur on fixed 60 Hz | ~0 for VRR; one extra fetch per pixel for the blend | M |
| 7 | **Rolling-scan beam simulation and BFI** at 100-240 Hz | CRT-like motion clarity: about 50 % less motion blur at 100 Hz and about 79 % at 240 Hz | the tube pass runs every refresh: 0.6-1.1 ms per refresh at 1080p; at 4K and 240 Hz, discrete GPUs only | M-L |
| 8 | **HDR output** (HDR10 PQ and scRGB) | Full-strength masks and scanlines at real CRT brightness | ~0.05 ms (encode) plus a UI composite at 4K | L |
| 9 | **Phosphor persistence:** per-channel afterglow on the same history | Faint trails behind bright objects on black, as on a real tube | < 0.05 ms | S |
| 10 | **Tube geometry and convergence:** continuous curvature (spherical or cylindrical), corner radius, vignette amount, TV overscan, static and edge misconvergence, aperture-grille damper wires | The difference between a cheap portable and a monitor | +30-50 % of the tube pass with convergence on | S-M |

Next in line: a procedural **bezel with reflections, glare and ambient
light** (section 11.10, 0.4-1.0 ms at 4K), GPU timing (unit D0), and parity
for the web port.

---

## 1. Ferrite's display today

Read from `crates/ferrite/shaders/*` and `crates/ferrite/src/video/*` on
2026-12-07. The web port (`ports/web/web/js/video.js`) carries a GLSL ES
3.00 copy of the same four filters for WebGL2.

**Pipeline.**
- **Per present:** one render pass. It clears, draws one full-screen
  triangle with the filter's fragment shader into the letterboxed
  viewport, then draws the egui meshes.
- **Upload:** the emulator frame (352x296 `0xFFRRGGBB`, or 704x296 on the
  TC2048) is copied on every present into the slot's `B8G8R8A8_UNORM`
  image, with two frames in flight.
- **Inputs:**
  - five `vec4` push constants (crop, sizes, origin plus flags plus frame
    counter, `crt`, `crt2`);
  - one combined image sampler (linear, clamp).
- **Swapchain:**
  - `B8G8R8A8_UNORM` with `SRGB_NONLINEAR` preferred; an sRGB format is
    handled by pre-decoding;
  - FIFO, Mailbox or Immediate;
  - three images.
- **Missing:** no offscreen images, no history, no GPU timestamps.
  Vulkan 1.1 with classic render passes.

**Display sync.**
- On displays at 49-51 Hz or a multiple of that (k = 1-4: 50, 100, 150,
  200 Hz), the app redraws on every vblank under FIFO and runs one
  emulated frame every `k` vblanks.
- Otherwise the emulation is paced by the audio clock, and only new
  frames are presented.

**Palette.** The core writes RGB from a fixed palette: normal 0xD7, bright
0xFF, and ULAplus 3:3:2 entries expanded. The shaders never see the colour
index, the machine model or anything about the frame beyond its pixels.

| Filter | What it does per output pixel |
|---|---|
| Sharp | Nearest texel. |
| Smooth | Sharp-bilinear: nearest inside a texel, with a ramp one output pixel wide at texel edges. |
| CRT | **Geometry:** a fixed barrel warp when curvature is on; rounded corners at 3 %.<br>**Lines:** two nearest Spectrum lines, each a Gaussian beam with sigma 0.16-0.30 line heights by the square root of the channel value, normalised so a flat field keeps its average.<br>**Horizontal:** two texels with a `smoothstep(0.3, 0.7)` edge (a sharp RGB beam).<br>**Mask:** in output pixels.<br>- grille: 3-pixel RGB stripes;<br>- slot: stripes plus a dark row every 4, staggered 2 rows per triad column;<br>- shadow: 6-pixel triads shifted 3 pixels per row.<br>The mask is divided by its average so a flat field keeps its brightness.<br>**Glow:** a 3x3-tap blur at 1.75 texel spacing, added on top.<br>**Vignette:** `16xy(1-x)(1-y)` to the power 0.3, mixed at 0.6.<br>**Light:** linear, with 2.4 gamma in and 2.2 out.<br>**Fade-outs:** scanlines fade in between 1.5 and 2.5 output pixels per line; the mask between 2 and 3 output pixels per Spectrum pixel. |
| PAL TV | **Per line:** BT.601 YUV.<br>- Luma: Gaussian, sigma 0.38 texels (+0.25 x RF), about 2.4 MHz.<br>- Chroma: Gaussian, sigma 1.15 x bleed texels (about 0.8 MHz at bleed 1), averaged with the line above (the delay line).<br>**RF:** a 10 % luma ghost 5 pixels to the right, and white luma noise of +-5 % x RF from a hash of position and frame counter.<br>Then the CRT tube above. |

The bandwidth figures use our conversion: a Gaussian of sigma `s` pixels
is 3 dB down at `f = 0.1325 x f_pixel / s`, with `f_pixel` = 7 MHz.

**Cost as written.** Everything is computed per output pixel.
- **PAL:** it evaluates its horizontal filters for two lines per output
  pixel, each over `2r+2` taps from two rows (r = 3 at the default bleed,
  6 at bleed 2 or with RF). That is 32-56 texel fetches per output pixel,
  as many YUV conversions and twice as many `exp`s, plus the 9 glow taps:
  roughly 800-1,500 ALU operations per pixel by instruction count.
  - Estimated **2-3 ms at 1080p and 7-12 ms at 4K** on an Iris Xe class
    iGPU (about 1 TFLOP/s achieved).
- **CRT:** about 150-250 operations and 13 fetches; an estimated
  0.6-1.0 ms at 1080p and 2.5-4 ms at 4K.
- **No measurements exist.** These are estimates. Nothing measures GPU
  time yet: the headless `render_ms_avg` is CPU wall time including the
  read-back. On this machine (RX 9070 XT) a 1080p PAL run reported
  0.25 ms and a 4K CRT run 2.9 ms of that CPU-side time.

**Seen in a headless 1080p PAL screenshot** (slot mask, curvature,
vignette, RF 0.5):
- clean, pleasant colour bleed;
- RF noise is a fine, uniform grain;
- the mask is a fine 3-pixel pattern whatever the window size.

---

## 2. Survey of shader families

The table lists the main families, compressed from the shader headers,
licence files and author posts that the research read (sources [S1]-[S35]).
Cost uses two published yardsticks:

- **Jetson Nano load** in parts per thousand (‰). 1000 means the GPU
  could not keep up. Measured by a forum user in 2020 [S29].
- **ms per frame** for 320x240 in and 2880x2160 out on an RX 9060 XT.
  Measured by the crt-beans author in 2026 [S30].

**Licences.** The libretro `slang-shaders` repository has no top-level
licence; each file or folder carries its own [S1]. Ferrite declares no
licence yet. Whatever it chooses, writing our own code from descriptions
of techniques keeps it free of GPL obligations, so we must not copy code.
Even "study closely" should favour the permissive sources, listed at the
end of this section.

| Family | Technique | Passes and cost | Licence (as stated) | Source |
|---|---|---|---|---|
| **crt-royale** (TroggleMonkey) | Generalised-Gaussian beam over 3 (2-6) lines, width by brightness. Static per-channel convergence. Mask tiles (grille, slot, shadow) resampled with Lanczos to a triad size or triad count. Bloom pass that redistributes light the mask would clip. Halation and diffusion from a blurred low-res copy. Spherical or cylindrical curvature with heavy antialiasing. | 12 passes. Heavy; "doesn't really shine until at least 1440p"; Intel compatibility presets exist. Nano 587 ‰ | GPL-2.0-or-later | [S2][S3] |
| **crt-guest-advanced** (guest.r, after Dr. Venom) | Afterglow feedback buffer. Colour/gamut pre-pass. Average-luminance "raster bloom". Narrow glow and wide bloom/halation buffers. Beam with separate centre and edge shape and brightness widening. Sharpness. Final pass at output resolution: 15 mask types with a slot overlay and size/zoom, deconvergence (static or growing to the edges), noise, hum bar, corners. NTSC and PAL variants put an encode/decode stage in front. | 12 passes (-fast 9, -fastest 5, mini 1); NTSC/PAL 19. 1.94 ms at 2880x2160 | GPL-2.0-or-later. The bundled NTSC and PAL passes carry **no** licence text | [S4][S5] |
| **crt-lottes** (Timothy Lottes, original) | Linear light. 3 lines x 3-5 texels with exponential (Gaussian-like) weights, separate horizontal and vertical "hardness". A wider bloom pass. Fixed 3-pixel or 6-pixel masks in output pixels that multiply by light/dark rather than going to black. Barrel warp. | 1 pass, about 42 fetches per pixel. Nano > 1000 ‰ | **Public domain** | [S6] |
| **CRTS / crt-lottes-fast** (Lottes 2018) | 8-tap (or 2-tap) horizontal filter, scanline thinness, exposure matching by a tonemapper, grille/grille-lite/shadow masks at display-pixel scale. The mask is deliberately not warped. | 1 pass. Nano 257 ‰ | **Unlicense** | [S6] |
| **lottesRVM** (Lottes 2021) | 240p mode where line thickness varies with colour and output is renormalised, so peak brightness barely drops. 480p grille mode. | 2 passes, cheap | **Unlicense** | [S6] |
| **crt-geom** (cgwg and others) | Rays cast onto a tilted sphere, corner rounding. Lanczos2 horizontal filter. Generalised-Gaussian beam whose exponent grows with brightness. 3x vertical oversampling against moiré. Many subpixel masks. | 1 pass. Nano 436 ‰ | GPL-2.0-or-later | [S7] |
| **crt-geom-deluxe** | crt-geom plus power-law phosphor persistence (feedback), halation blur and LUT masks | 5 passes | GPL-2.0-or-later | [S7] |
| **crt-easymode** (+ halation) | Lanczos-like horizontal filter with an S-curve for sharpness. Luminance-dependent beam. Parametric dot/stagger mask with an integer size. The halation variant adds blur and threshold passes. | 1 pass (0.61 ms at 2880x2160); halation 5 passes | "GPL" (no version) | [S8] |
| **crt-hyllian** (+ sinc, ntsc, fast) | Cubic (Mitchell-Netravali B/C) or windowed-sinc horizontal filter with anti-ringing. Min/max beam width. 17 masks with sizes keyed to a 1080p/4K target switch. RGB/BGR toggle. Optional glow chain. | 1-5 passes. Nano 260-301 ‰ | **MIT** | [S9] |
| **zfast-crt** (Greg Hogan) | Sharpened linear filter. Luminance-dependent scanline darkness. Monochrome fine or coarse mask. | 1 pass; Raspberry Pi 3 at 1080p60; 0.33 ms at 2880x2160 | GPL-2.0-or-later | [S10] |
| **crt-pi** (davej) | Linear or sharper horizontal blend, scanlines that widen with brightness, green/magenta or stripe mask, multisampling against moiré | 1 pass; full speed on every Pi at 1080p | GPL-2.0-or-later | [S11] |
| **crt-consumer** | Convergence X/Y, slot and Lottes masks, in-pass glow, interlacing, separate NTSC module | 1 pass | GPL-2.0-or-later | [S12] |
| **newpixie-crt** / `crtemu.h` (Mattias Gustavsson) | Accumulation buffer (ghosting/persistence), blur for glow, curvature, scanlines, vignette, "wiggle", frame | 4 passes | **MIT or public domain** (dual) | [S13][S14] |
| **crt-1tap** (fishku) | One bilinear fetch per pixel. The beam's coverage of each output pixel is integrated analytically (box filter), so scanlines do not alias at any scale. | 1 pass, 1 fetch | **CC0** | [S15] |
| **gtu** (aliaspider) | YIQ with separate Y/I/Q signal bandwidths, optional composite, Gaussian scanlines, TVL | 3 passes. Nano 273 ‰ | GPL-3.0 | [S16] |
| **crt-beans** (Andrew Duffey) | Models a scanning spot. Input band-limited by a raised-cosine filter. Spot width by brightness. Separable estimate of the scanline integral in linear light, without clipping. Masks: fixed triad count across the screen (550 by default), subpixel, or mono; "masks have no brightness cost". Glow from mips. RGB, S-Video or NTSC front ends. | fast 3 passes (0.50 ms) to rgb 12 passes (1.47 ms); ntsc 1.64 ms at 2880x2160 | **MIT** | [S17][S30] |
| **MAME HLSL** | NTSC encode/decode, colour, deconvergence (linear and radial), scanlines, defocus, mask, phosphor life, distortion, multi-level bloom | 11 passes. Nano 479 ‰ | **BSD-3-Clause** | [S18] |
| **Cathode Retro** (DeadlyRedCube) | Generator (RGB to composite or S-Video, phase, artefacts, noise), decoder, then a CRT stage. Mask textures with mipmaps, tiled once per output size. Integrated sine scanlines. Diffusion from a blurred copy. Previous-frame persistence. Ray-cast sphere. 4 texels per colour-carrier cycle. | about 11 passes; "great at 4k" | **MIT**; the LICENSE file changed to **Boost 1.0** in December 2025; both permissive | [S19] |
| **pal-r57shell** | PAL composite of NES palette data: raw decode, delay line, colorimetry, optional subpixels and scanlines | 1 pass | **Public domain** | [S20] |
| **pal-singlepass** (svofski) | PAL modulation and demodulation through a model channel: FIR low-pass, phase noise, dot crawl, colour bleed | 1 pass | **BSD-2-Clause** | [S21] |
| guest PAL / NTSC passes; Maister NTSC; ntsc-adaptive | YUV/YIQ encode and decode in 2-3 passes | 2-3 passes | **none stated** | [S5][S22] |
| ntsc-md-rainbows | MAME NTSC tuned for Mega Drive rainbows | 2 passes | BSD-3-Clause | [S22] |
| blargg (port) | Simplified port of blargg's C NTSC filter | 2 passes | none; presumably LGPL | [S22] |
| patchy-ntsc | Y/C encode, noise, separation, decode | 8 passes | GPL-3.0 (only) | [S22] |
| mame-ntsc (Shadertoy port) | MAME's old NTSC | 2 passes | old MAME, **non-commercial** | [S22] |
| **Mega Bezel** (HyperspaceMadness) | Bezel, tube glass, reflections and layers around a CRT core (guest by default; also EasyMode, Megatron, Royale geometry). Reflection from a downsampled, blurred copy mirrored at the screen edge. | POTATO 10 to SMOOTH-ADV 48 passes | GPL-3.0-or-later; included cores keep theirs | [S23][S24] |
| **koko-aio** (kokoko3k) | All in one: NTSC/PAL bleed, persistence, deconvergence growing to the edges, glow, halo, bloom, masks at core or screen scale with TVL, ambient "LED" light, bezel with reflection | 17 passes. About 85 fps at 1080p with everything on, Haswell iGPU | GPL-3.0 | [S25] |
| **Sony Megatron** (MajorPainTheCactus) | HDR-first. Masks lit at the panel's *subpixel* level from per-resolution, per-TVL pattern tables; scanlines and masks at full strength, brightness supplied by HDR peak. Per-channel beam and deconvergence. Display subpixel layout RGB/RWBG/BGR. No curvature and no bloom, by design. | 2-3 passes; light ("should run on a Pi4") | **No licence stated** (one embedded Microsoft MIT snippet) | [S26][S27] |
| ReShade ports | royale (GPL-2.0), guest (GPL-2.0-or-later in headers), RSRetroArch collection (no repository licence) | as the originals | as noted | [S28] |
| **Blur Busters / Lottes CRT beam simulator** | Rolling-scan simulation for high-refresh displays (section 4.1) | 1 pass per refresh, at source resolution | **MIT** (2024, Rejhon & Lottes; credit requested) | [M1][M2] |

Other permissive codebases worth knowing:
- hunterk's `subpixel_masks.h`: public domain; masks with notes on which
  output resolution suits each.
- crt-blurPi: MIT.
- ntsc-rs, a Rust composite simulator: MIT, except its GUI crate.
- librashader, a Rust runtime for slang presets: MPL-2.0 [S35][S31][S32].

**What each family does best**, in one line each:
- **royale:** physically motivated light transport (bloom that conserves energy, halation, diffusion).
- **guest:** the most complete set of controls, and good defaults at 1080p and 4K.
- **Lottes:** small, public-domain, and the origin of masks tiled in display pixels and not warped.
- **crt-1tap:** analytic anti-aliasing of the beam with one fetch.
- **crt-beans:** a clean signal-then-spot model and masks sized by triad count.
- **Megatron:** HDR and subpixel-exact masks.
- **Cathode Retro, svofski, r57shell:** composite as a real signal.
- **MAME HLSL:** radial convergence.
- **Mega Bezel and koko-aio:** presentation and ambient light.
- **Beam simulator:** motion.

**Licences that matter, in short.**
- *Permissive, safe to study:* Lottes (PD and Unlicense), the beam
  simulator (MIT), crt-beans (MIT), Hyllian (MIT), Cathode Retro (MIT,
  later Boost), crt-1tap (CC0), newpixie/crtemu (MIT or PD), hunterk's
  masks (PD), pal-r57shell (PD), svofski PAL (BSD-2), MAME HLSL (BSD-3),
  ntsc-rs (MIT).
- *GPL:* guest, royale, geom, easymode, zfast, crt-pi, gtu, Mega Bezel,
  koko-aio, patchy-ntsc. Read for ideas only.
- *No licence:* Sony Megatron, guest's PAL/NTSC passes, Maister NTSC,
  Shadertoy ports. All rights reserved by default.
- *Non-commercial:* mame-ntsc, and the text of the filthypants blog
  (CC BY-NC-SA).

---

## 3. Composite, RF and PAL, and what a real Spectrum looked like

Tags: **[P]** primary or technical source (service manuals, netlists,
datasheets); **[F]** forum or anecdote; **[D]** our own derivation;
**[U]** unverified.

### 3.1 The video path of each model

| Model | Path | Clocks | Outputs and known faults |
|---|---|---|---|
| **16K/48K/+** (Issues 1-6) | The ULA makes analogue luma (with sync) and two unmodulated colour-difference signals, U and V, and sets the burst timing. Level shifters feed an **LM1889**, which quadrature-modulates a 4.43 MHz subcarrier. Chroma is added to luma, then a UHF modulator on channel 36 [Z1][Z3][Z8] [P] | **Two unrelated crystals:** 14 MHz for the ULA and CPU, 4.433619 MHz for the encoder [Z1][Z18] [P] | **RF only.** Composite exists inside (on a ~2 V DC offset) and is a common mod [Z14]. No sound on RF; the beeper is the internal speaker [D/U].<br>Issues 1-2 have colour-bias trimmers; mis-set, they tint the picture yellow (blue means the TV fell back to SECAM) [Z13] [P].<br>The 6C001 ULA moved the burst timing and shifted the picture one character left [Z1] [P].<br>**Jail bars** (vertical banding on light plain colours) are attributed to noise on the +12 V RAM rail [Z12] [F]. |
| **128K / grey +2** | The ULA (7K010, later Amstrad 40056) gives **digital** R, G, B, BRIGHT and sync to a **TEA2000** PAL encoder, which feeds composite and RF [Z17][Z21] [P] | **One 17.7345 MHz crystal** (4 x the subcarrier): /4 for the encoder, /5 for the CPU (3.5469 MHz). The Technical Manual lists "elimination of dot crawl (single crystal operation)" [Z18][Z2] [P] | **RGB socket** (8-pin DIN): TTL R, G, B, separate TTL BRIGHT, composite and vertical sync, composite video 1.2 V p-p. How BRIGHT is mixed depends on the cable; a 68 ohm series resistor makes RGB "dull"; no SCART blanking [Z3][Z16] [P].<br>**Sound is mixed into the video path**: it distorts composite and makes some monitors lose colour (a one-capacitor fix) [Z19] [P].<br>Jail bars on RGB only [Z12] [F].<br>Sound on RF. |
| **+2A/+2B/+3** | Amstrad gate array, same TEA2000 composite circuit [Z21] [P] | Same single-crystal clocking as the 128K [D] | **Socket:** analogue RGB at 1.67 V p-p with BRIGHT mixed on the board, /CSYNC and audio. Pin 1 is +12 V, **not** composite; it is usable as SCART blanking. Composite needs a mod. 128K and +3 cables are not interchangeable [Z3][Z15][Z19] [P]. |

**Where the 48K's PAL alternation comes from.** The LM1889 is a plain
quadrature modulator; its literature shows no PAL line switch [Z11]. One
ULA expert describes the ULA as encoder-agnostic: it supplies YUV and the
syncs [Z4]. So the V alternation and burst must come from the ULA's own
U/V generation; the netlist shows burst signals feeding the ULA's video
output [Z8] [D/U]. The Sinclair Wiki confirms the 48K's two crystals
[Z6] and that the 128's sound is "modulated onto video" [Z7].

**Bright and black.** The netlist adds BRIGHT as a brightness increment
and forces the black level when all colour bits are zero. Bright black is
black [Z8] [P]. Some clones and NTSC machines differ [Z5].

**Timing (48K).**
- **Lines:** 224 T = 64.000 µs, exactly the PAL line. Each line is 256
  pixels of paper, 48 of right border, 96 of blanking and retrace, and 48
  of left border.
- **Frame:** 312 lines progressive (PAL fields have 312.5), so 50.08 Hz.
- **Sync:** vertical sync lasts 4 lines and is not serrated, with no
  equalising pulses [Z9][Z10] [P].
- **128K models:** 228 T x 311 lines, 64.28 µs lines, 50.02 Hz [Z18].

### 3.2 Dot crawl, per model [D]

PAL broadcast sets the subcarrier to `283.75 x f_line + 25 Hz`, which
together with 312.5-line interlaced fields gives the 8-field sequence. PAL
shows dot crawl as well as NTSC; the pattern differs [Z30][Z32].

**48K.**
- The line rate is exactly 15,625 Hz, so a line holds 283.7516 subcarrier
  cycles: the broadcast quarter-cycle offset per line, which draws
  diagonal patterns.
- A frame holds 312 x 283.7516 = 88,530.5 cycles. The pattern therefore
  inverts on every frame: a 25 Hz shimmer.
- The two crystals are unrelated: 1 ppm of mismatch adds about 0.09 cycles
  per frame, and ordinary tolerances are 30-50 ppm. So **every 48K crawls
  at its own speed and direction, and the crawl changes as it warms up.**
  The Service Manual says exactly this. It tells the technician to trim the
  14 MHz crystal (Issue 2) "to minimise the effects of beat frequencies
  which cause waves of distortion to flow across the screen", worst with
  red ink or green paper, and notes that temperature changes are visible
  [Z1] [P].
- **To simulate it:** a per-machine phase step per frame, a fraction near
  0.5 cycles.
- **Keep it subtle.** Owners report that composite from a 48K on an LCD
  shows smeary colour, very visible dot crawl and jail bars, while on a
  small CRT the dot crawl is "almost invisible" [Z23] [F, search snippet].
  The tube's own softness and mask hide much of it. A simulation that
  shows crawl as strongly as an LCD capture does would be wrong, so the
  defaults should be judged through the full tube.

**128K, +2, +2A, +3.**
- The pixel clock is 17.7345/2.5 = 7.0938 MHz, so a pixel is exactly 5/8
  of a subcarrier cycle and **the pattern repeats every 8 pixels**.
- A line is 456 pixel clocks = 285 cycles, and a frame is 311 x 285 =
  88,635 cycles. Both are integers.
- **So the cross-colour pattern is static**: "hanging dots" on colour
  edges and fixed colour patterns on fine detail, never crawling. That is
  the manual's "elimination of dot crawl".
- Unverified: whether the TEA2000's PAL switch, over an odd 311-line
  frame, flips each line's V phase every frame, which would add a faint
  25 Hz flicker to the V part of the pattern.

### 3.3 Bandwidth in Spectrum pixels [D]

System I (UK) carries 5.5 MHz of luma, FM sound at +6 MHz, and
negative vision modulation [Z31]. U and V are about 1.3 MHz each [Z30].
At the 48K's 7 MHz pixel clock:

- **Subcarrier.** One subcarrier cycle is 1.58 pixels (1.6 on 128K
  models).
- **1-pixel dither.** An on/off checkerboard has its fundamental at
  3.5 MHz, **inside the chroma band** (4.43 +- 1.3 MHz).
  - A notch or band-pass decoder softens it and decodes part of it as
    false colour: rainbow **cross-colour on dithered shading**, which is
    everywhere in Spectrum art.
  - Two-pixel stripes (1.75 MHz) are mostly spared.
  - RGB and separated Y/C paths show neither effect.
- **Colour edges.** The edge rise takes about 2 pixels at 1.3 MHz; with
  consumer decoders' narrower band, expect 2.5-3 pixels of colour smear.
  Attributes change every 8 pixels, so cells stay distinct with soft
  edges.
- **Gaussian equivalents.** `sigma_px = 0.1325 x 7 MHz / f_3dB`:
  - luma 5.5 MHz -> 0.17 px;
  - luma behind a 4.43 MHz notch, about 3 MHz -> 0.31 px;
  - chroma 1.3 MHz -> 0.71 px;
  - chroma 0.6 MHz -> 1.55 px.

### 3.4 Delay line

- **PAL-D** averages each line's chroma with the previous line (a 1H
  delay line). This cancels phase errors as small saturation losses and
  halves vertical colour resolution.
- **PAL-S** (no delay line) shows phase errors as **Hanover bars**:
  alternate lines tinted in opposite directions.
- Some 1970s Japanese sets used simplified designs to avoid the
  Telefunken patent [Z30].
- That most 1980s UK sets were PAL-D is widely assumed but unverified.
- **On the Spectrum** [D]:
  - With PAL-D, every horizontal attribute boundary gets one line of mixed
    colour.
  - A mis-biased Issue 1-2 board (U/V offsets) gives a steady tint on
    PAL-D, and Hanover bars on PAL-S.

Ferrite's PAL filter already averages with the line above; it has no
PAL-S option.

### 3.5 RF artefacts

- **Ghosting** comes from multipath. Delayed copies also shift hue,
  because the chroma phase changes [Z34].
- **Modulator drift.** The modulator drifts as the machine warms and the
  TV needs retuning [Z22] [F]. Near-misses of fine tuning change
  sharpness and can trip the colour killer [general].
- **Sound.** The 6 MHz sound carrier exists only on 128K-family RF. There
  the audio is also injected before the encoder, which disturbs chroma
  [Z19].
- **Snow, AGC pumping and peak-white flaring** have no Spectrum-specific
  sources [U]. With negative modulation, impulse interference shows as
  dark specks. The brightened composite mod flared on whites [Z20].
- **Hum bar** [D]. Mains hum on the TV makes a dark horizontal bar. The
  Spectrum's 50.08 Hz frame against 50 Hz mains would make such a bar roll
  through the picture about every 12.5 s [Z37]. No Spectrum-specific
  report was found.

### 3.6 Overscan: how much border a TV showed

- **Overscan.** Consumer TVs overscanned 5-10 % in total. BBC safe areas
  are about 3.5 % (action) and 5 % (title) per side [Z33].
- **Horizontal** [D]. The active PAL line is about 52 µs, or 364 pixels at
  7 MHz. The ULA paints 352 pixels (48 + 256 + 48). With 5-10 % overscan,
  330-345 pixels are visible: **about 37-45 pixels of side border**.
- **Vertical** [D]. About 287 active lines; with overscan, 260-275
  visible: **about 34-41 lines of border top and bottom**. A RetroArch
  user's estimate of about 344x284, and a reply estimating about 264
  visible lines, agree [Z26].
- **Other conventions.** Fuse and x128 show 320x240 (32 px sides,
  24 lines top and bottom), tighter than a TV [Z29][E9]. Ferrite's
  "Normal" border is 320x256; "Full" (352x296) is more than a TV
  showed.
- **The 6C001 ULA** shifted the picture 8 pixels left, so 48K borders were
  not even symmetric [Z1].

### 3.7 Levels, black, gamma, aspect

- **PAL levels.** No 7.5 IRE setup: black equals blanking. BT.470 assumes
  a display gamma of 2.8; real tubes were about 2.2-2.5 [Z30][Z31].
- **TV controls.** Brightness, contrast and colour (saturation); PAL sets
  have no hue control.
- **Colours.** No measured per-colour Y/U/V table exists for any model
  [U].
  - Emulator palettes put non-bright at 0xC0 (Fuse 1.6) to 0xD8 (Lospec,
    85 %) [Z27][Z28]. Ferrite uses 0xD7.
  - Wikipedia derives its sRGB values from 85 % and 100 % voltages with
    gamma 2.8, says the real colours "are currently unknown" and probably
    less saturated, and flags this as needing citation [Z5].
  - So the palette and the CRT gamma should be parameters, not
    constants.
- **Pixel aspect.** Square PAL pixels are 7.375 MHz [Z35], so a 48K pixel
  is 1.054 wide and a 128K pixel 1.040. Ferrite's `pal_pixel_aspect`
  already gives these.
- **CRT versus LCD.** Viewers of real CRTs report less saturated colour,
  less deep black, and bright pixels bleeding into their neighbours [Z36].

**Captures and measurements of real ULA video.**
- **Gate-level netlist** of the 6C001 ULA, which shows the sync, burst
  and BRIGHT logic [Z8], with a sync analysis derived from it [Z9].
- **An FPGA board** that taps the ULA directly and outputs component
  video at 288p or 576p. Its write-up calls the stock RF picture "awful"
  in hindsight [Z24].
- **RGBtoHDMI** has a "Spectrum 48K (9 colour YUV)" profile, so 48K
  colours can be captured digitally [Z25].
- **Forum material:** one owner's DC level readings of Y, U and V on a
  48K (a search snippet only) and the composite-mod reports above.
- **Missing:** no published table of per-colour voltages.

**A calibration opportunity.** The user owns a 1982 Issue 2 machine (see
`HWTEST.md`). A cheap composite capture of it, showing S2's test tape and
a colour-bar screen, would give Ferrite real data for `normal_level`,
saturation, chroma bandwidth and the machine's own crawl rate. Few
emulators have that. It is optional and not needed for the units in
section 12.

### 3.8 What this means for Ferrite

1. **Three signal paths.**
   - The 48K's YUV -> LM1889 composite/RF, with free-running crystals.
   - The 128K's TTL RGB, or composite through a locked TEA2000.
   - The +2A/+3's analogue RGB, with RF unless modded.

   The machine model sets the clock relation; the preset sets the
   connection.
2. **A modelled subcarrier.** It makes dither cross-colour, 48K crawl and
   128K static patterns appear by themselves, with the right
   per-model behaviour.
3. **Chroma bandwidth.** About 0.6-1.3 MHz, with a notch or simple comb
   for luma separation, and PAL-D by default with PAL-S as an option.
4. **Model-specific faults** as optional strengths:
   - 48K jail bars;
   - Issue 1-2 tint;
   - 128K audio in the composite signal;
   - 128K jail bars on RGB.
5. **TV overscan.** About 5-8 % per side for the period TV presets.
   Monitors show more.
6. **Parameters, not constants:** the non-bright level (0.75-0.85) and
   the CRT gamma (2.2-2.8).

---

## 4. Motion and timing

### 4.1 The CRT beam simulator (rolling scan)

Mark Rejhon (Blur Busters) and Timothy Lottes released it in December
2024 under the MIT licence; the header asks for credit [M1][M2].

**How it works**, in our words, from the commented reference shader:
- **Three clocks.** The display refresh, the simulated CRT refresh and the
  content rate are kept apart. With `R` = display Hz / CRT Hz (a real
  number, such as 4.79 for 50.08 Hz content at 240 Hz), host refresh
  number `f` is subframe `f mod R` of CRT frame `floor(f / R)`. The beam
  is at height `(f mod R) / R`.
- **Photon budget.** Each source pixel is converted to linear light `L`.
  It gets a budget of `L x R x gain`, in units of "one refresh at full
  output". The budget is laid out as an interval starting where the beam
  crosses the pixel's row, and each refresh outputs the overlap of that
  interval with its own time window.
  - Dim pixels flash once, briefly, as the beam passes.
  - Bright pixels spill over into the following refreshes ("variable
    per-pixel persistence"), which also looks like phosphor fade.
  - The time average is `gain x L`, so the brightness cost is `gain`,
    not `1/R`. The recommended gain is about 0.5 at 120 Hz and 0.7 at
    240 Hz and above.
- **History.** It reads the last three source frames; rows the beam has
  not reached yet still show the previous frame. Scaling, scanlines and
  masks run **after** it.
- **Non-integer ratios work** (2.4 and 2.75 are given as examples), but
  integer ratios are recommended.
- **LCD retention.** An LCD drives each pixel with alternating polarity,
  and a lit/dark pattern repeating at an even ratio can build up a DC
  bias that leaves image retention. The anti-retention option offsets
  even ratios by 0.001 so the pattern drifts. OLEDs do not need it.
- **Display requirements:**
  - SDR with a known gamma (2.2 or 2.4); a mismatch shows as horizontal
    banding.
  - HDR, ABL and the monitor's own strobing off.
  - **VRR off.** Every refresh must get a new image, and a missed vblank
    shows as a flash.
  - Some FALD/mini-LED backlights lag; slow or asymmetric pixel response
    (some VA panels) bands.
  - OLED looks best [M1][M2][M3][M7].
- **Benefit.** Motion blur falls by `1 - 1/R`: 50 % at a 2x ratio, 75 %
  at 4x, 87.5 % at 8x. For 50.08 Hz content at 240 Hz that is about 79 %
  (our arithmetic).
- **Integrations:**
  - RetroArch "shader sub-frames" since 1.18 (integer counts only: 2 at
    120 Hz, 4 at 240 Hz); the libretro preset needs 1.20 or later.
  - ShaderBeam, a Windows desktop overlay (MIT).
  - TestUFO demos [M4][M5][M7].

### 4.2 Black frame insertion and strobing

BFI shows the image on some refreshes and black on the rest. Brightness
and motion persistence both scale by lit/total.
- RetroArch's BFI covers 60 Hz multiples.
  - It warns that rapid flicker may cause image persistence.
  - It advises against non-multiples (144, 165 Hz) and against 120 Hz if
    retention appears. IPS LCDs are at risk; OLEDs and odd ratios are not
    [M4][M5][M6].
- LCD-safe variants in `subframe-bfi/`:
  - a public-domain one that swaps the lit/dark cadence every minute;
  - a GPL-3 adaptive one.
- **For 50 Hz content BFI is clean only at 100, 150 or 200 Hz.**
  - At 120 Hz (2.4) the lit refreshes land unevenly and beat.
  - 150 Hz is odd, so it is safe from the polarity problem (our
    inference from [M2][M4]).
- **Monitor strobing** (ULMB, DyAc and similar) is hardware BFI.
  - It needs content rate = refresh rate = strobe rate, or every frame is
    flashed twice and doubles [M10].
  - Most strobing works only at 85-120 Hz and above, so it cannot strobe
    50 Hz content directly. It must be off when the software simulator
    runs.

### 4.3 Phosphor persistence

P22 colour phosphors are red Y2O2S:Eu, green ZnS:Cu,Al and blue ZnS:Ag
[M11]. Measured times to fall to 1/100 of peak [M12]:

| Phosphor | To 1/100 | Remaining after 8 ms | Remaining after 16 ms |
|---|---|---|---|
| red | 1.9 ms | 0.25 % | 0 |
| green | 7.5 ms | 0.95 % | 0.6 % |
| blue | 7.0 ms | 0.9 % | 0.5 % |

**What this means for a simulation:**
- The early decay is fastest for green and blue (tens of µs to 10 %), and
  europium red is slower (around 1 ms to 10 %). The visible long tail,
  though, is green and blue, because zinc-sulphide decay follows a power
  law [M12][M13].
- A tail is invisible on an sRGB display only below about 0.0003 linear,
  so 0.5 % after one 50 Hz frame **is** visible on black [M14].
- crt-guest's afterglow keeps about 0.8 of the previous value per content
  frame for dark pixels; bright pixels reset it [M15]. That is roughly a
  95 ms e-folding time at 50 Hz: deliberately stronger than physics.
- crt-geom-deluxe uses a power-law feedback [M16].
- **For Ferrite:**
  - decay per unit of real time, not per frame;
  - per channel;
  - in linear light and in a float image.

### 4.4 50 Hz content on 60, 120 and 144 Hz screens

- **The judder.**
  - At 60 Hz, 5 frames cover 6 refreshes, so one frame in five is shown
    twice: a 10 Hz hitch, plainly visible in smooth-scrolling games.
  - 120 Hz (2.4) and 144 Hz (2.88) are not integer ratios either.
  - Ferrite's display sync already handles 50, 100, 150 and 200 Hz
    exactly (one emulated frame every `k` vblanks).
- **The options**, as RetroArch and MAME document them [M17][M20]:
  - **Switch the display to 50 or 100 Hz.** Smooth. A 50.08 Hz emulation
    on a 50.00 Hz display slips one frame every 12.5 s unless the
    emulation is slowed by 0.16 %, which Ferrite's display sync does.
    winit can change modes on X11, Windows and macOS through exclusive
    fullscreen; **Wayland ignores it** [M18].
  - **VRR** (FreeSync, G-Sync, adaptive sync). The display follows the
    content's 50.08 Hz. Best for most users with a 60 Hz VRR screen.
    50 Hz is just above the common 48 Hz minimum; displays whose minimum
    is higher depend on low-framerate compensation (frame doubling to
    100.16 Hz).
  - **Run at 60 fps.** Wrong for the Spectrum (20 % fast).
  - **Blend or interpolate.** Smooth but soft.
  - **Accept the judder.**
- **Linux VRR:**
  - On Wayland the compositor decides, not the client.
    - KWin: Never, Automatic (fullscreen) or Always.
    - GNOME: non-experimental since 50.
    - sway: `adaptive_sync` per output.
  - With FIFO, each present latches at the next opportunity, so the
    refresh follows the app's cadence. Mesa uses fifo-v1 and
    commit-timing on Wayland [M22][M31][M32][M33].
  - X11: fullscreen flipping windows only, and needs the driver option
    on amdgpu [M34].
- **Vulkan presentation timing:**

| Extension | What it gives | Status (late 2026) |
|---|---|---|
| VK_KHR_present_id / present_wait | Wait until a present is shown; measure the vblank phase and missed vblanks | widely available; in `ash` 0.38 |
| VK_KHR_present_id2 / present_wait2 | Same, with support checked per surface | ratified 2025-05; Mesa 25.2+ [M21] |
| VK_EXT_present_mode_fifo_latest_ready | Tear-free FIFO that shows the newest ready image at each vblank | Vulkan 1.3.297; NVIDIA; not in Mesa [M23] |
| VK_EXT_present_timing | Presents at an absolute or relative time; feedback on when the first pixel was visible; reports the refresh duration; reports VRR by an "infinite" refresh interval | spec 1.4.335 (Nov 2025). Mesa 26.1 lists it for RADV, ANV, NVK, Turnip, Honeykrisp and panvk; per the 26.1 and 26.2 notes as summarised by the research pass (not re-checked here), Wayland came in 26.1 and X11 in 26.2. NVIDIA 595 series. **Not in the released `ash` 0.38**, only in ash master [M22][M24]-[M27][M30] |

On Wayland, absolute-time presents also need the compositor's
commit-timing protocol. KWin 6.8 and GNOME 50 have it [M28][M29].

### 4.5 Flicker blending in other emulators

- **mGBA** offers interframe blending: "Simple" (50:50 with the last
  frame), "Smart" (only pixels detected as flickering) and "LCD ghosting"
  [M35].
- **slang-shaders** has the same set: `mix_frames`, `mix_frames_smart`
  (detects flicker over 6 frames; GPL-2), response-time and motion-blur
  shaders [M37].
- **ZEsarUX** lists Gigascreen and interlace effects and a "Persistence"
  filter [M38].
- **Spectaculator and ZXSpin:** a third-party plugin removes GigaScreen
  and 3-colour flicker by gamma-correct blending of consecutive frames
  [M39].
- **Unreal Speccy's "noflic"** (frame averaging) is often mentioned but
  is unverified here.
- With the beam simulator at 240 Hz, GigaScreen appears naturally as a
  25 Hz alternation, exactly as on a CRT. Blending is for everyone else.

---

## 5. HDR and brightness

### 5.1 Why masks dim the picture

- **The arithmetic** (ours). On white:
  - An RGB stripe mask passes 1/3 of each primary, RGBX 1/4, and a
    2-pixel magenta/green mask 1/2.
  - Scanlines remove another 30-50 %.
  - A full-strength mask with scanlines ends at 15-35 % of the panel's
    white.
- **A forum measurement** [M40]:
  - a 4K HDR1000 panel gave 412 nits with the mask alone and 314 nits
    with mask plus scanlines;
  - about 250 nits on full white "feels like a CRT".
- **How SDR shaders compensate:**
  - a mask boost (Ferrite's divide-by-average is one);
  - "preserve mask strength" clipping policies;
  - mask-aware bloom and halation (guest);
  - Halo, which spreads bright pixels over the dark gaps (koko-aio)
    [M41][M42].
- **The trade-off.** Boosting clips highlights and washes the mask out
  where it is most visible: on bright areas.

### 5.2 HDR as the fix

- **Megatron's approach.** Megatron draws mask and scanlines at full
  strength and gets the light back from the display's HDR peak [M43][M44]:
  - it asks for DisplayHDR 600 at least, and 1000 "to have the head
    room";
  - the defaults are peak 1000 nits and paper white 200 nits;
  - the user sets the peak to the display's own and tunes paper white by
    eye.
- **WOLED panels.** Plain RGB masks never light the white subpixel, so
  the usable peak is lower there [M45].
- **RetroArch's HDR menu** [M46]:
  - Off, HDR10 or scRGB;
  - paper-white brightness;
  - gamut expansion;
  - subpixel layout RGB/RBG/BGR;
  - a warning that scRGB can soften strict masks, because the compositor
    re-encodes to HDR10 after the mask is drawn.

### 5.3 What Vulkan needs

- **Colour spaces.** `VK_EXT_swapchain_colorspace` (instance extension)
  adds the HDR colour spaces [M47]. The usual pairs are:
  - `A2B10G10R10_UNORM_PACK32` (or A2R10G10B10) with `HDR10_ST2084_EXT`:
    BT.2020 primaries and the PQ curve, 4 bytes per pixel, can be
    scanned out directly;
  - `R16G16B16A16_SFLOAT` with `EXTENDED_SRGB_LINEAR_EXT` (scRGB): linear
    BT.709 with 1.0 = 80 nits, 8 bytes per pixel, re-encoded by the
    compositor.

  The application applies the transfer function itself.
- **Detection.** Enumerate (format, colour space) pairs.
  - On Mesa/Wayland the list reflects what the *compositor* supports, not
    whether the output is in HDR mode now. Seeing HDR10 does not mean HDR
    is active (an inference from Mesa's WSI source, not a documented guarantee) [M48].
- **Metadata.** `VK_EXT_hdr_metadata` sends mastering primaries,
  luminance range, MaxCLL and MaxFALL.
  - Always send min < max: one NVIDIA driver forwarded min = max = 0,
    which KWin treats as a protocol error and answers by killing the
    client [M49].
- **Reference white.** PQ's reference white is 203 nits (BT.2408). The
  Wayland protocol recommends 2.5375 (203 nits) as graphics white for
  scRGB [M50].
- **Peak luminance.** Neither Vulkan nor winit (0.30, 0.31 beta) reports
  it. On Wayland it would need a direct color-management-v1 query; winit
  issue #4131 is open [M60].
- **ash.** The crates.io release has swapchain_colorspace and
  hdr_metadata.

### 5.4 Platform state, late 2026

| Platform | HDR for a Vulkan window |
|---|---|
| Linux, Wayland | Works. color-management-v1 has been in wayland-protocols since 1.41 (2025), in staging; whether it has left staging is unverified. Mesa 25.1+ implements it with VK_EXT_hdr_metadata in its Wayland WSI, so the old VK_hdr_layer is no longer needed. NVIDIA from the 595 series. Compositors: KWin (HDR since Plasma 6.0), GNOME 48+, sway 1.12 with wlroots 0.20, gamescope (its own path) [M51]-[M58] |
| Linux, X11 | **No HDR.** Mesa's X11 WSI offers only SRGB_NONLINEAR [M48] |
| Windows | Works with Windows HDR on, through HDR10 or scRGB swapchains (general knowledge, not re-verified) |
| macOS | MoltenVK exposes the HDR colour spaces on EDR displays (partly unverified) [M59] |
| Web port | WebGL2 has no HDR output; out of scope |

---

## 6. Display resolution and masks

- **Mask size versus resolution.** A phosphor mask is drawn in output
  pixels, so its pitch is quantised to whole pixels. Megatron's tables
  give an aperture-grille period in pixels per triad, by display
  resolution and simulated TVL (TV lines per picture height) [M61][S26]:

| Display | 300 TVL (consumer TV) | 600 TVL (good monitor) | 800 TVL | 1000 TVL (broadcast) |
|---|---|---|---|---|
| 1080p | 4 (RGBX) | 2 (magenta/green) | none possible | none possible |
| 4K | 7 (RRGGBBX) | 4 (RGBX) | 3 (RGB) | 2 (magenta/green) |
| 8K | 13 | 7 | 5 | 4 (RGBX) |

- **Why two pixels is the floor at 1080p.** A stripe LCD has R, G, B
  subpixels in each pixel. Lighting R and B in one pixel and G in the
  next gives three evenly spaced primaries in two pixels: the smallest
  colour mask that still reads as one. Anything finer turns into no mask
  at all.
- **Slot and shadow masks** also need a vertical period (up to 12x8
  pixels at 300 TVL), so realistic ones need 4K, and 8K for fine pitches
  [S33][S26].
- **How the good shaders size masks:**
  - fixed patterns in display pixels with a size multiplier (Lottes, crt-pi, guest's size and zoom, Hyllian's 1080p/4K switch);
  - explicit tables per resolution and TVL (Megatron);
  - a triad count across the picture, resampled (royale's Lanczos-resized tiles, crt-beans' 550-triad default, Cathode Retro's mipmapped tiles);
  - core-scale versus screen-scale masks (koko-aio warns that core-scale masks show moiré at high TVL) [S3][S17][S19][S25][S34].
- **Subpixel layout:**
  - Megatron: RGB / RWBG (WOLED) / BGR.
  - guest: RGB / BGR.
  - koko-aio: many presets.
  - RetroArch's HDR menu: RGB/RBG/BGR.
  - No shader handles QD-OLED's triangular layout. On such panels a
    luminance-only ("mono") mask or no mask is the honest choice.
- **Curvature and moiré.** Warp the *sampling* of the picture, but take
  the mask from the fragment's own position (unwarped). The mask then
  stays locked to the physical subpixels and cannot alias against them.
  Ferrite already does this. crt-royale instead warps a mask it rendered
  flat, with heavy antialiasing: costlier [S3][M62].
- **Physical scale of period sets** (our arithmetic from typical figures):
  - A 14-inch portable TV with about 0.6-0.7 mm triad pitch has about
    400-450 triads across, roughly 1.2-1.3 per Spectrum pixel (352
    across). That is about 300 TVL: easy to draw at 1080p (4-5 pixels per
    triad) and very good at 4K.
  - A 0.25-0.3 mm aperture-grille monitor has about 900-1000 stripes
    (600-750 TVL). It needs 4K to be drawn at its real pitch. At 1080p it
    falls back to the 2-pixel magenta/green pattern, which reads as
    roughly 540 TVL.
  - **The coarse period TVs are therefore the easiest to simulate
    faithfully.**

---

## 7. Presentation: bezel, reflections, glare

- **Mega Bezel** [M63][M64]:
  - After the CRT pass the picture is linearised and downsampled, with
    mips, then blurred into a diffuse copy and a full-screen glow copy.
  - A full-resolution pass mirrors these across the screen edge onto the
    bezel. It mixes sharp, diffuse and glow layers, blurs more with
    distance from the edge, adds noise for surface texture, and fades
    radially and at the corners.
  - Static glass-shine and diffuse images sit on top.
  - Presets are ordered by GPU cost down to a "potato" level without
    reflections.
- **koko-aio** [M42][M65]:
  - Bezel reflection from an image whose channels mark the reflective
    areas.
  - "Ambient light LEDs" that sample the picture edges with temporal
    smoothing and react at once on scene cuts.
  - A spot light on the glass.
  - An option to update the surroundings at half rate.
  - An anti-burn-in drift for OLEDs.
- **The generic recipe** (synthesis), all cheap next to the CRT pass:
  - a small blurred copy or mip chain of the CRT output;
  - a mirrored lookup with blur growing with distance;
  - an exponential moving average for ambient light;
  - a static glare term.
- **Ferrite's rule.** All bezel art is procedural or drawn by us. No
  images from those projects, no manufacturer designs, no logos.

---

## 8. Other emulators and modern hardware

| Product | How it presents the picture | Praise and complaints found |
|---|---|---|
| **Spectaculator** 9.1 | TV presets: RGB Monitor (default, effects off), SCART RGB, Composite Video, and Aerial (RF), "typical of 1980s TVs". Scanlines, pixel smoothing, black-and-white TV. TV effects switch off below 200 % zoom [E1]. | Its preset-by-connection design is the model for section 10. A third-party plugin adds gamma-correct GigaScreen and 3-colour blending, which says the built-in display lacked it [E2]. |
| **Fuse** | PAL TV 2x/3x/4x filters (colour blending, reduced chroma resolution, softening). NTSC filters from blargg's library with ten controls (artefacts, bleed, fringing, sharpness and others). TV scanline filters. Black-and-white mode [E8]. | Wikipedia says its filters look "significantly different" from a real Spectrum [Z5] [U]. Shows 320x240 by default. |
| **ZEsarUX** | Interlace, scanlines and GigaScreen effects; snow; lost-sync effects; Persistence and Blur filters; a "perfect" 48K palette (its own claim) [E3]. | Interlace only in ULAplus, Timex or Spectra modes [snippet]. |
| **Retro Virtual Machine** | Green-phosphor shader, background blur, overlay/LCD effect, an exact "snow" bug [E4]. | No PAL or composite model is documented. |
| **SpecIde** | `--scanlines` (darker odd lines), `--average` (fields averaged), interlace, GigaScreen double-scan, `--sync` to the host display, meant for 50 Hz modes only [E5]. | Same idea as Ferrite's display sync. |
| **Clock Signal (CLK)** | Generates the machine's composite signal and decodes it on the GPU, so composite artefacts are "present and correct"; the Spectrum is supported [E6]. | The closest existing thing to section 11.3's signal stage. |
| **Spectral** | "RF/CRT experience", which it says is "not physically accurate", plus external shaders [E7]. | |
| **SpecEmu, EmuZWin, ZXSpin, Unreal Speccy** | Little documentation found. Unreal Speccy's "noflic" frame blending is folklore here [U]. | |
| **Spectrum Next** (HDMI/VGA) | 50/60 Hz select, scanlines off/75/50/25 % [E11]. HDMI uses a 13.5 MHz dot clock with 216 T (50 Hz) or 214.5 T (60 Hz) lines, unlike VGA/RGB [E12]. A later core fixed the HDMI timing on KS2 boards; the 50 Hz 128K frame "is the most important" [E10]. | HDMI defaulted to 60 Hz because every display takes it, at the cost of timing; multicolour and Nirvana engines need 50 Hz VGA/RGB [snippets]. |
| **"The Spectrum" (Retro Games, 2024)** | 720p HDMI; 50/60 Hz chosen at setup with a 20 s test ("choose 50Hz for the best experience"); "Sharp pixels" or "CRT effect" (scanlines plus softened pixel edges); border from none to full; decorative frames; ULAplus colours [E13]. | **Praise:** simple options (VGC) [E14]; emulation "pretty much spot-on" (Time Extension) [E16].<br>**Complaints:** PCGH dislikes the CRT effect's rounded pixels [E15]; GamesRadar finds the settings sparse [E18].<br>No published input-lag measurement was found. The user owns one; S2's test tape can compare it with Ferrite. |
| **GigaScreen in hardware** | Pentagon-class boards, eLeMeNt ZX and MB03+ produce GigaScreen in hardware without flicker [Z5]. | On CRTs the 50 Hz alternation was "too noticeable"; interlace modes were "too prominent" [Z5]. |

**What users want, read across these.**
- **Connection-based presets** (Spectaculator).
- **A plain 50 Hz path** (The Spectrum, the Next, SpecIde's sync).
- **Flicker-free GigaScreen** (the plugin, the hardware boards).
- **No over-soft "CRT" look.** Rounded, blurred pixels are the common
  complaint.

Clock Signal is the only Spectrum emulator found that models the composite
signal itself. None found offers resolution-aware masks, HDR or rolling
scan for the Spectrum.

---

## 9. Gap analysis

Each row compares one item with the best practice found and names the
unit that closes the gap (section 12).

| # | Item | Ferrite today | Best practice found | Gap | Unit |
|---|---|---|---|---|---|
| 1 | Beam / scanlines | Gaussian; width grows with brightness (sigma 0.16-0.30); normalised; fades in from 1.5-2.5 px per line | Generalised Gaussian with a shape control and per-channel widths (royale, guest, Megatron); the beam integrated over each output pixel so it never aliases (crt-1tap, crt-beans) | Fixed widths; point-sampled beam (mild unevenness at non-integer scales) | D5 |
| 2 | Horizontal filter | 2-tap sharp edge (CRT); Gaussian Y and C (PAL) | Band-limited signal at signal rate, with a sharpness or peaking control (crt-beans, gtu, Cathode Retro) | No bandwidth or sharpness control on RGB; no ringing or peaking | D1, D7 |
| 3 | Phosphor mask | Fixed 3 px grille, 3x4 slot, 6 px shadow in output pixels; strength; fades out when too fine | Pattern per pixel pitch and TVL (Megatron tables, guest size/zoom, hyllian 1080p/4K); RGB/BGR/OLED layout; slot sizes for 4K | No size or TVL; no 2-px magenta/green at 1080p; no BGR or OLED mode; slot mask too coarse at 4K and too fine in small windows | D4 |
| 4 | Mask brightness | Divide by mask average; bright colours clip | Mask-aware bloom and halation, "preserve mask" policies (guest, royale bloom); HDR headroom (Megatron) | Clipping; no choice of policy; no HDR | D4, D5, D11 |
| 5 | Glow / halation | 3x3 taps at 1.75 texels, bilinear on gamma-encoded data, additive | Separate narrow glow and wide halation and diffusion blurs at low resolution, in linear light (royale, guest, crt-beans) | Radius far too small for halation; gamma-space filtering | D5 |
| 6 | Curvature | On/off, one barrel amount, 3 % corners | Continuous amount, spherical or cylindrical (royale, geom); mask not warped (all) | One amount; no cylindrical (aperture grille); fixed corners | D6 |
| 7 | Vignette | On/off at 0.6 | Amount | Trivial | D6 |
| 8 | Convergence | None | Static and edge-growing per-channel offsets (guest, MAME radial, koko, Megatron) | Missing | D6 |
| 9 | Composite | Y/C Gaussians plus line average | Real modulation and demodulation at about 4 samples per carrier cycle (Cathode Retro, svofski, r57shell, Clock Signal) | No subcarrier: no cross-colour, no dot crawl, no hanging dots; no PAL-S; no notch or comb choice; not model-aware | D7 |
| 10 | RF | 10 % ghost at 5 px; white luma noise | Band-limited noise, chroma noise, hum bar (guest), ghosts that shift hue | Noise not band-limited; no chroma noise, hum, sound interference or tuning drift | D7 |
| 11 | Colour levels | Fixed palette 0xD7/0xFF; CRT gamma 2.4 fixed | Colour and gamut pass (guest, Megatron colour systems); TV controls (Fuse's ten composite controls) | No per-model levels, gamma, brightness, contrast, colour or sharpness | D7 |
| 12 | Black level and room light | True black | Ambient reflection on the glass (koko spot; Mega Bezel glass images) | Missing; a lit room's grey tube is a big part of the period look | D6 |
| 13 | Persistence | None | Per-channel feedback (guest afterglow, geom-deluxe, MAME, Cathode Retro) | Missing; needs history | D8 |
| 14 | Flicker blending | None (raw alternation) | Smart per-pixel blending (mGBA, `mix_frames_smart`); the gamma-correct GigaScreen plugin | **Known gap**; on 60 Hz screens GigaScreen beats irregularly | D2 |
| 15 | BFI / rolling scan | None | CRT beam simulator (MIT); RetroArch sub-frames; LCD-safe BFI | Missing; Ferrite's display sync is half of the infrastructure | D9, D10 |
| 16 | 50 Hz on 60/120/144 Hz | Exact sync only at 50/100/150/200 Hz; otherwise judder | VRR guidance and exact-rate sync (RetroArch, MAME `-syncrefresh`), present timing | No VRR-aware mode; no fractional sync; no judder blend | D10 |
| 17 | HDR | None (SDR UNORM only) | HDR10 or scRGB with paper-white and peak settings (Megatron, RetroArch) | Missing | D11 |
| 18 | Bezel and reflections | None | Mega Bezel and koko-aio reflections, glare, ambient light | Missing (only with our own procedural art) | D12 |
| 19 | Overscan | Border crops: Full, Normal (32), Small (16), None | A TV crop of 5-8 % per side, plus rounded raster corners | No "as a TV showed it" setting | D6 |
| 20 | Presets | None | Preset libraries (guest, Mega Bezel, Spectaculator's connection presets) | Missing | D3 |
| 21 | Measurement | None | Per-shader timing tables (crt-beans) | No GPU timestamps; cost is guesswork | D0 |
| 22 | Cost structure | All work per output pixel | Signal-rate passes, then a light output pass (all multipass families) | PAL is expensive at 4K on iGPUs | D1 |
| 23 | Web port | Same four filters in GLSL ES | (same as above) | Must not fall far behind | D13 |

Not gaps: interlace modes (the Spectrum is progressive) and the Timex
512-pixel mode (the shaders already scale by `hscale`).

---

## 10. Presets

Each preset is a complete set of display settings and has a generic name.
Choosing a machine model does not change the preset. The **model** decides
the clock behaviour: 48K crawl, 128K static patterns, levels. The
**preset** decides the connection and the tube. Editing any value shows
"Custom (based on ...)".

The presets:

1. **Portable colour TV, 1982, through the aerial socket.** A 14-inch
   delta-gun shadow-mask portable with a coarse pitch (about 300 TVL),
   soft focus and strong curvature. It is fed RF from a 48K's
   modulator, in a lit room. Close to the user's own 1982 machine
   (probably an Issue 2) on a typical set.
2. **Family TV through the aerial socket.** A 20-22-inch living-room
   set with an in-line gun and slot mask, better focus and moderate
   curvature, also on RF.
3. **Composite colour monitor.** A 14-inch home-computer monitor on a
   modded composite feed. Little overscan, sharp, no RF.
4. **128K/+2 through RGB SCART into a TV.** The cleanest a family TV got:
   RGB straight to the guns, the TV's slot mask, overscan and curvature.
5. **Aperture-grille RGB monitor.** A quality RGB monitor (about 600
   TVL): cylindrical tube, fine stripes, one damper wire, sharp.
6. **Professional video monitor.** Broadcast-grade, 800 TVL or more.
   Thin, strong scanlines from a tight spot, nearly flat, underscanned.
   Best at 4K, or with HDR.
7. **Clean modern.** No tube: sharp-bilinear pixels and the full border.
8. **Upscaler scanlines** (extra). The look of modern HDMI scalers and
   re-creations: integer scale, flat 50 % scanlines, no mask or
   curvature.
9. **Aperture-grille TV (Trinitron style)** (added in D3, at the user's
   request). A flat-faced 1990s home TV with vertical phosphor stripes
   and the two faint support wires across the picture: an aperture
   grille coarser than preset 5 (400 TVL), curved left to right only,
   two damper wires at a third and two thirds of the height, a little
   brighter and more contrasty than the family TV, darker (tinted) glass,
   fed RGB through SCART. No composite variant: presets have no variants.
   No brand names or logos.

Config values (`video.preset`, `--look`): `portable-rf`, `family-rf`,
`composite-monitor`, `rgb-scart-tv`, `grille-monitor`, `pro-monitor`,
`clean`, `upscaler`, `aperture-tv`. The gallery lists the TVs first, so
`aperture-tv` comes after `rgb-scart-tv`.

### 10.1 Existing parameters (Ferrite's names)

| Setting | 1 Portable RF | 2 Family RF | 3 Comp. monitor | 4 RGB SCART TV | 5 Grille monitor | 6 Pro monitor | 7 Clean | 8 Upscaler | 9 Aperture TV |
|---|---|---|---|---|---|---|---|---|---|
| `filter` | pal | pal | pal | crt | crt | crt | smooth | crt | crt |
| `border` | full | full | full | full | full | full | full | normal | full |
| `aspect` | pal | pal | pal | pal | pal | pal | pal | pal | pal |
| `integer_scaling` | off | off | off | off | off | off | user | on | off |
| `crt.scanlines` | 0.40 | 0.60 | 0.70 | 0.60 | 0.85 | 1.00 | - | 0.50 | 0.65 |
| `crt.mask` | shadow-mask | slot-mask | slot-mask | slot-mask | aperture-grille | aperture-grille | - | none | aperture-grille |
| `crt.mask_strength` | 0.35 | 0.30 | 0.30 | 0.30 | 0.40 | 0.45 | - | - | 0.35 |
| `crt.glow` | 0.12 | 0.10 | 0.08 | 0.10 | 0.06 | 0.03 | - | 0 | 0.10 |
| `crt.curvature` (becomes an amount) | 0.8 | 0.5 | 0.35 | 0.5 | 0.3 | 0.15 | - | 0 | 0.4 |
| `crt.vignette` (becomes an amount) | 0.6 | 0.35 | 0.2 | 0.3 | 0.1 | 0 | - | 0 | 0.2 |
| `pal.colour_bleed` | 1.4 | 1.1 | 1.0 | - | - | - | - | - | - |
| `pal.rf` (becomes a macro, see below) | 0.5 | 0.25 | 0 | - | - | - | - | - | - |

### 10.2 New parameters

Section 11.12 defines them.

| Setting | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 |
|---|---|---|---|---|---|---|---|---|---|
| `signal.path` (from `filter` and `pal.rf`, D7) | rf | rf | composite | rgb | rgb | rgb | - | rgb | rgb |
| `signal.subcarrier` (cross-colour, crawl) | on | on | on | - | - | - | - | - | - |
| `signal.decoder` | notch | notch | notch | - | - | - | - | - | - |
| `signal.delay_line` | on | on | on | - | - | - | - | - | - |
| `signal.luma_mhz` | 2.5 | 3.0 | 4.0 | 5.0 | 8.0 | 10.0 | - | 10.0 | 5.5 |
| `signal.normal_level` | 0.84 | 0.84 | 0.84 | 0.80 | 0.84 | 0.84 | 0.84 | 0.84 | 0.80 |
| `signal.crt_gamma` | 2.5 | 2.5 | 2.4 | 2.4 | 2.4 | 2.4 | - | - | 2.4 |
| `signal.saturation` | 1.15 | 1.05 | 1.0 | 1.0 | 1.0 | 1.0 | - | 1.0 | 1.05 |
| `signal.brightness` / `contrast` (TV controls) | 0 / 1 | 0 / 1 | 0 / 1 | 0 / 1 | 0 / 1 | 0 / 1 | - | 0 / 1 | 0.01 / 1.08 |
| `signal.sharpness` (peaking) | 0 | 0.1 | 0.2 | 0 | 0 | 0 | - | 0 | 0 |
| `signal.noise` | 0.25 | 0.12 | 0 | 0 | 0 | 0 | - | 0 | 0 |
| `signal.ghost` / `ghost_px` | 0.12 / 6 | 0.06 / 5 | 0 | 0 | 0 | 0 | - | 0 | 0 |
| `signal.hum` | 0.08 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 |
| `signal.jail_bars` | 0.15 | 0.10 | 0.10 | 0.10 (128K RGB) | 0 | 0 | - | 0 | 0.10 (128K RGB) |
| `signal.audio_crosstalk` (128K family) | 0.3 | 0.2 | 0.2 | 0 | 0 | 0 | - | 0 | 0 |
| `crt.beam_min` / `beam_max` | 0.22 / 0.36 | 0.18 / 0.32 | 0.15 / 0.28 | 0.18 / 0.32 | 0.14 / 0.27 | 0.11 / 0.24 | - | flat 0.5 | 0.16 / 0.30 |
| `crt.mask_tvl` | 300 | 350 | 400 | 350 | 600 | 800 | - | - | 400 |
| `crt.mask_layout` | auto | auto | auto | auto | auto | auto | - | - | auto |
| `crt.halation` | 0.15 | 0.12 | 0.08 | 0.12 | 0.06 | 0.03 | - | 0 | 0.10 |
| `crt.raster_bloom` (added in D5) | 0.015 | 0 | 0 | 0 | 0 | 0 | - | 0 | 0 |
| `crt.curvature_shape` | spherical | spherical | spherical | spherical | cylindrical | cylindrical | - | - | cylindrical |
| `crt.corner_radius` | 0.06 | 0.04 | 0.03 | 0.04 | 0.02 | 0.01 | - | 0 | 0.03 |
| `crt.overscan` (% per side) | 7 | 6 | 3 | 6 | 2 | 0 | 0 | 0 | 5 |
| `crt.convergence` / `misconvergence` (Spectrum px) | 0.3 / 0.6 | 0.2 / 0.4 | 0.1 / 0.2 | 0.2 / 0.4 | 0.05 / 0.15 | 0 / 0.05 | - | - | 0.15 / 0.3 |
| `crt.damper_wires` | 0 | 0 | 0 | 0 | 1 | 0 | - | - | 2 |
| `crt.ambient` (room light on the glass; display space since the D7 follow-up) | 0.035 | 0.03 | 0.025 | 0.035 | 0.012 | 0 | - | 0 | 0.012 |
| `crt.persistence` / `persistence_ms` | 0.3 / 8 | 0.25 / 8 | 0.2 / 8 | 0.25 / 8 | 0.15 / 6 | 0.1 / 5 | 0 | 0 | 0.2 / 7 |
| `motion.flicker_blend` | auto | auto | auto | auto | auto | auto | auto | auto | auto |
| `bezel.style` (if enabled) | portable | tv | monitor | tv | monitor | monitor | none | none | tv |

### 10.3 Notes on the presets

- **Mask pitch at low resolution.** At 1080p the 600 and 800 TVL masks
  fall back to the 2-pixel pattern (about 540 TVL). The UI should say so,
  rather than silently drawing a coarser monitor than chosen.
- **`rf` stays as a single slider.** It sets `noise`, `ghost`, `hum` and a
  luma softening together, so the existing setting and the web port keep
  working.
- **Model faults only appear where the model had them.** `jail_bars` and
  `audio_crosstalk` apply only on those models (48K composite and RF;
  128K-family composite and RGB).
- **Display-dependent switches.** HDR, BFI and rolling scan belong to the
  display, not the period look. They are separate switches that any
  preset can use. Rolling scan sets `flicker_blend` to off by default,
  because the 25 Hz alternation then looks as it did on a tube.
- **Default for new users: preset 7, Clean modern.** Today's default
  filter is Smooth, so nothing changes for them. The first-run or Display
  menu offers the gallery, with thumbnails from the headless renderer.

---

## 11. Design

### 11.1 Principle: signal rate first, output rate last

- **Today:** everything happens per output pixel.
- **Proposed:** split the work by the rate at which it changes.
  - Work that depends only on the emulated frame runs **once per emulated
    frame at signal resolution**: 352 or 704 x 296, oversampled
    horizontally. That is 0.1-0.4 million samples, against 2.1 million
    output pixels at 1080p and 8.3 million at 4K.
  - The output-resolution pass becomes light. It reads a decoded,
    band-limited, linear-light image with hardware bilinear filtering.

Every multipass family in section 2 is built this way.

### 11.2 Passes and images

Per **new emulated frame** (only when the frame sequence number
changes), each at signal resolution:

| # | Pass | Reads | Writes |
|---|---|---|---|
| P1 | **Signal** (11.3): levels, connection, TV controls, faults | raw framebuffer (RGBA8), per-frame metadata | `sig` (RGBA16F, `W_s` x 296; `W_s` = 4 x 352 for composite/RF, 2 x 352 for RGB) |
| P2 | **History** (11.4): flicker blend and persistence | `sig`, raw-frame ring (3 x RGBA8), persistence image | `vis` (RGBA16F, same size); updates the ring and the persistence image (ping-pong) |
| P3 | **Halation** (11.5): downsample 2x, then a separable H and a V blur | `vis` | `halo` (RGBA16F, 176 x 148) |

Per **present** (per refresh when motion simulation is on):

| # | Pass | Reads | Writes |
|---|---|---|---|
| P4 | **Beam simulation** (11.8), only with BFI or rolling scan, at signal resolution | `vis` of the last 3 frames (a ring), subframe phase | `beam` (RGBA16F) |
| P5 | **Tube** (11.6, 11.7), output resolution, letterboxed viewport | `beam` or `vis`, `halo` | Swapchain directly (SDR, no bezel: one pass, like today), or `tube` (RGBA16F, or A2B10G10R10 at 4K) when a composite pass follows |
| P6 | **Compose** (11.9, 11.10): bezel, reflection, glare; HDR encode; the UI layer in HDR | `tube` and its mips, `ui` | Swapchain |
| - | **egui** | - | Into the swapchain after P5/P6 (SDR); into `ui` (RGBA8) in HDR mode |

**Memory.** Signal-side images total under 20 MB at any output size. At
4K, `tube` is 33-66 MB, its mips about 9 MB and `ui` 33 MB; they exist
only when bezel or HDR is on.

**History is single, not per frame in flight.** It is updated in
submission order on the one queue, with image barriers, not once per slot.

**Vulkan.** Add offscreen render passes, one per format. Use a per-slot
uniform buffer for the display parameters; they outgrow the 128-byte
push-constant minimum. Keep push constants for per-pass values (pass
index, subframe phase). Descriptor sets: one small layout per pass, as
today's `DisplayPipeline` does, built once.

**What the renderer needs to know.** `FrameInput` gains a per-frame
record:
- the frame sequence number (so history advances only on new frames);
- the model (clock relation);
- the 128K screen-bank flip flag;
- the audio level per scan line (for `audio_crosstalk`; 311-312 floats
  that the core already has);
- a "discontinuity" flag (reset, rewind jump, turbo, snapshot load) that
  clears history.

### 11.3 Signal stage (P1)

**Composite and RF path** (our design; the technique is textbook PAL,
described in our own words):

1. **Levels.** From the palette index, or the RGB as today, to a level:
   non-bright at `normal_level`, bright at 1.0, black at 0. ULAplus
   entries go through the same curve.
2. **Encode.**
   - Y, U, V by BT.601.
   - Chroma: `C = U sin(phi) + s V cos(phi)`, where `s` = +-1 alternates
     per line (the PAL switch).
   - `phi` follows the model's clock relation (section 3.2):
     - 48K: a per-line step of 0.7516 cycles and a per-frame step near
       0.5 cycles, plus the machine's own drift;
     - 128K family: exactly 5/8 cycle per pixel, 285 per line, 88,635 per
       frame.
   - Composite = Y + C, sampled at 4 samples per Spectrum pixel (about
     6.3 per carrier cycle).
   - The faults are added here: jail bars (a faint fixed pattern in x),
     audio crosstalk (the line's audio level times a small gain), the
     Issue 1-2 U/V bias.
3. **RF** (if the path is RF):
   - a delayed, attenuated copy (ghost, with the matching chroma phase
     shift);
   - band-limited noise: white noise through a short low-pass, so it
     forms the horizontal streaks of real snow rather than per-pixel salt;
   - a hum bar rolling at 50.08 - 50 Hz;
   - a luma softening.
4. **Decode.**
   - Luma: the composite through a **notch** at the subcarrier (or a
     low-pass at `luma_mhz`), or a simple two-line **comb**.
   - Chroma: band-pass, multiplied by the regenerated `sin(phi)` and
     `s cos(phi)`, then low-passed at the chroma bandwidth (`colour_bleed`
     maps to 0.6-1.3 MHz).
   - The demodulated U and V of the previous line are needed for the
     PAL-D average. The pass evaluates two lines per invocation (cost x2,
     still tiny), or a second small pass combines them.
   - PAL-S skips the average.
5. **TV controls and output.**
   - brightness (black offset), contrast, saturation, sharpness (a small
     high-boost on luma);
   - YUV to RGB;
   - to linear light with `crt_gamma`;
   - written as RGBA16F.

Filters are short FIRs at signal rate: about 15-25 taps each, Gaussian or
raised-cosine windows designed from the MHz settings.
- **Cost.** 1408 x 296 x about 100 operations, around 40 M per frame.
- **Where the artefacts come from.** Cross-colour, dot crawl and hanging
  dots are not drawn. They appear because the signal really is modulated
  and demodulated, so their per-model behaviour follows from the clocks.

**RGB path:**
1. Levels; for the 128K, cable-mixed BRIGHT.
2. A gentle horizontal low-pass at `luma_mhz`, which gives today's sharp
   edge at high values.
3. Jail bars where the model had them.
4. TV controls, then linear light.

Oversampling is 2x.

**Portability.** All of it is fragment shaders over offscreen targets.
They port to WebGL2: RGBA16F render targets need `EXT_color_buffer_float`,
which is widely available.

### 11.4 History: flicker blending and persistence (P2)

**Flicker detection** works on the **raw** frames, comparing exact
palette colours, so decoding noise cannot fool it.
- Let `a`, `b` and `c` be the pixel in the current, previous and
  before-previous frames.
- A pixel is "alternating" when `a == c` and `a != b`.
- An age counter in the alpha channel keeps it blended for about 8
  frames after the last detection. Without it, blending would pop on and
  off as sprites move.
- 3-colour (RGB plane) tricks are caught by `a == d` (three frames back)
  with `a != b` and `a != c`. That needs a ring of 4 raw frames.

**Modes:**
- **Off:** the current frame (accurate on 50/100 Hz displays and with
  rolling scan).
- **Auto:** blend where detected.
  - Two-frame alternation: the mean of the current and previous decoded
    frames, in linear light.
  - Three-frame cycles: the mean of three.
  - The core's screen-flip flag forces a whole-frame blend while the 128K
    bank toggles on every frame.
- **Always:** the mean of the current and previous frames everywhere.
  This also smooths 25 Hz sprite flicker, at the cost of motion trails.

**Persistence.** A per-channel trail image `T`, updated per emulated
frame:
- `T = max(S, T x d_c)`, with `d_c = exp(-dt / tau_c)`;
- shown as `S + k x max(T - S, 0)`.

`dt` is the real frame period, so the decay does not change when frames
are dropped or doubled. `tau` comes from `persistence_ms` (time to 10 %
for green), with red at 0.3x and blue at 0.9x, after the P22 data in
section 4.3. `k` is the `persistence` strength. The defaults are subtle
(section 10).

**Resets.** History clears on discontinuities (reset, rewind jump,
snapshot load) and freezes while paused.

### 11.5 Halation and glow (P3)

- **Halation.**
  - `vis` is box-downsampled 2x, then blurred with a separable Gaussian
    (sigma `halation_radius`, about 3-6 Spectrum pixels, 13 taps per
    direction at 176 x 148: negligible).
  - The tube pass **adds** `halation x halo`: light scattered inside the
    faceplate, which brightens dark surroundings of bright areas.
- **Glow.** The narrow "glow" (sigma about 0.7-1.5 pixels) is a
  **redistribution**: `mix(c, blurred, glow)`. It conserves energy and
  softens bright edges. It is taken from `vis` with a wider bilinear
  footprint and needs no extra pass.
- **Brightness compensation in SDR** (`mask_policy`):
  - *Preserve brightness:* the mask is weakened where the boosted value
    would clip, i.e. only where `c x m / avg > 1`. White stays white,
    and the mask shows in mid-tones.
  - *Preserve mask:* clips, which is today's behaviour.

  Halation fills the gaps either way.
- **Raster bloom** (optional, for the portable preset). The picture's
  scale breathes by `1 + raster_bloom x average luminance`. The average
  comes from the smallest blur level.

### 11.6 Tube (P5)

Per output pixel:

- **Geometry.**
  - `curvature` is an amount; `curvature_shape` is spherical (warp in x
    and y) or cylindrical (x only, for aperture grilles).
  - `corner_radius`; `overscan` scales the raster about its centre before
    the warp.
  - The mask is **not** warped. It stays in output pixels, as today, so
    there is no moiré.
- **Beam.**
  - The two nearest lines, as today, with sigma between `beam_min` and
    `beam_max` by brightness.
  - The Gaussian is **integrated over the output pixel's vertical
    footprint** (a difference of two error-function approximations)
    instead of point-sampled. Scanlines then stay even at any non-integer
    scale, and the 1.5-2.5 pixel fade-in can go.
  - Horizontal: one bilinear fetch per line from `vis`, which is already
    band-limited and oversampled.
- **Convergence.**
  - R and B are evaluated at their own offsets (G is the reference):
    `convergence` gives a static offset; `misconvergence` adds an offset
    growing with the square of the distance from the centre, pointing
    outwards.
  - Cost: 6 line fetches instead of 2.
- **Mask:** section 11.7.
- **Damper wires.** One or two faint horizontal lines at fixed screen
  heights, a known aperture-grille trait. Not on shadow or slot masks.
- **Halation** is added (11.5).
- **Ambient light.** `col = col + ambient x (1 - col) x tint`: the grey of
  a lit room on the glass. This is what makes a period tube's "black"
  look period. Applied in display space, after the tube's gamma (a
  black screen shows `ambient` of white; see the D7 follow-up in 14).
- **Vignette and corners.** Both as today, as amounts.
- **Output.** SDR: `encode_output` as today. HDR and compose paths: linear
  light to `tube`.

### 11.7 Resolution-aware mask

- **Inputs.**
  - `mask_tvl`: triads per picture height, the community's "TVL"
    (section 6).
  - `mask_layout`: auto, rgb, bgr or mono.
- **Period.** `p = round(viewport_height / mask_tvl)` output pixels per
  triad, with a minimum of 2. Below 2, fall back to 2 and tell the user
  (or switch to mono).
- **Stripe patterns per period.** The rule (stated generally, not taken
  from any table): light each primary's subpixels so the lit **physical**
  subpixels are evenly spaced across the period. On an RGB-stripe panel
  that gives:
  - 2: magenta, green;
  - 3: R, G, B;
  - 4: R, G, B, black;
  - 5: about R, R+G, G+B, B, black;
  - 6: R, R, G, G, B, B;
  - 7: R, R, G, G, B, B, black;
  - larger periods scale the same way.

  BGR mirrors the order. **Mono** gives bright/dark columns of white at
  the same period: for WOLED, QD-OLED and rotated panels, where a colour
  mask cannot line up with the subpixels.
- **Slot and shadow masks** add a vertical period
  `q = clamp(round(p x 4/3), 3, 8)` with a half-period stagger per
  column. At 1080p, slot and shadow masks reduce to "fake" versions (the
  stripe mask plus a light row pattern), as koko-aio does for low
  resolutions.
- **Auto layout.** Ferrite cannot query the panel's subpixel order. Auto
  means RGB, and the UI offers BGR and Mono with a test pattern.
- **Fade-out.** Masks fade out when `p` would be 2 but the picture is so
  small that one Spectrum pixel covers fewer than 2 output pixels (small
  windows, as today).

### 11.8 Motion: BFI and rolling scan (P4)

- **When it is allowed.**
  - The display refreshes at 100 Hz or more.
  - The present mode is FIFO.
  - The window is not occluded, and VRR is not in use (11.8.4).
  - When any condition fails, it switches itself off, with a note in
    Statistics.
- **Safety.** A first-use dialog warns about flicker sensitivity
  (photosensitive epilepsy), and that BFI on even ratios can leave
  temporary image retention on some LCDs.

#### 11.8.1 Frame mapping

- **Integer ratios** (100, 150, 200 Hz). Ferrite's display sync already
  runs exactly one emulated frame per `k` vblanks, so subframe
  `i = vblank mod k` maps exactly. No timestamps are needed. **This is
  unit D9.**
- **Fractional ratios** (120, 144, 165, 240 Hz).
  - Generalise display sync to a real ratio `R = refresh / frame_hz`.
    Each vblank adds 1 to a phase accumulator; a new emulated frame runs
    each time the accumulator crosses a multiple of `R`.
  - The audio pacer's dynamic rate control (+-0.5 %) already absorbs the
    small difference between the display clock and 50.08 Hz.
  - The beam position is `frac(phase / R)`. **This is unit D10.**
  - The beam simulator reference handles non-integer `R` [M2].
- **Missed vblanks.** Count them with `VK_KHR_present_wait` and
  `present_id` where available, and report them in Statistics. Use
  `VK_EXT_present_timing` when `ash` exposes it: it is in ash master only,
  so either a git dependency or a small hand-written loader for that one
  extension (decide in D10).

#### 11.8.2 BFI

- `k - 1` black subframes per frame at integer ratios, with a gain
  setting.
- **Anti-retention on even ratios** (100 and 200 Hz on LCDs): swap which
  subframe is lit every minute. The public-domain BFI shader does the
  same [M9].
- 150 Hz needs nothing.

#### 11.8.3 Rolling scan

This is the reference simulator's photon-budget idea (section 4.1) in our
own words, extended with HDR headroom.

For each source pixel in linear light `L` (in units of SDR white),
display headroom `H` (1 in SDR; peak over paper white in HDR), gain `g`
and ratio `R`:

- **Energy.** The pixel must emit `E = g x L x R` "full-refresh units"
  per frame.
- **Emission.** It emits at intensity `H` for `E / H` refreshes, starting
  when the beam reaches its row. Subframe `i` shows the overlap of that
  interval with `[i, i+1)`, times `H`.
- **Rows the beam has not reached** show the remainder of the previous
  frame's interval, so the last frames are needed (`vis` ring, as in the
  reference [M2]).
- **Result.** Dim pixels flash briefly; bright pixels last longer. With
  HDR headroom everything gets shorter (sharper motion).
- **Tail.** An optional exponential tail (`persistence_ms`) can replace
  the hard edge for looks.

P4 runs at signal resolution (tiny); P5 then runs every refresh. This
"exact" mode costs the tube pass times `R` per emulated frame. Two
options keep that within budget:
- **Cached tube:** P5 once per frame into `tube`, then per refresh one
  fetch plus the ratio `beam(L) / L` from `vis`. This is cheaper, but it
  scales mask peaks along with the source pixel and so clips more; use it
  only when the budget demands.
- **Scissoring:** P5 only over the rows whose output changes this
  subframe, which is valid when the tail is short.

#### 11.8.4 VRR and 50 Hz on 60 Hz

- **When VRR is active:**
  - present each emulated frame at once under FIFO (Ferrite already
    presents only new frames), so the display follows 50.08 Hz;
  - disable BFI and rolling scan.
- **Detection.**
  - `VK_EXT_present_timing` reports VRR (an "infinite" refresh interval).
  - Without it, measure presentation intervals: a VRR display shows
    intervals of 19.97 ms where a fixed 60 Hz display shows 16.7/33.3 ms.
    Otherwise, a user switch.
  - Wayland clients cannot request VRR; the compositor decides (KWin
    Automatic enables it for fullscreen windows).
- **Fixed 60 Hz, no VRR:** offer **Judder: Off | Blend**.
  - Blend shows, at each 60 Hz vblank, the linear mix of the two
    emulated frames around that vblank's time, weighted by the time
    phase.
  - It trades the 10 Hz hitch for a slight blur. Purists keep Off; the
    UI explains both.
  - The 50 Hz display mode remains the best answer. On Wayland the user
    must set it in the compositor, since winit cannot.

### 11.9 HDR output

- **Instance and device.** Enable `VK_EXT_swapchain_colorspace` and,
  where present, `VK_EXT_hdr_metadata`.
- **Format choice** (today it is done once, in `choose_format`).
  - HDR10: `A2B10G10R10_UNORM_PACK32` or `A2R10G10B10` with
    `HDR10_ST2084_EXT`.
  - scRGB: `R16G16B16A16_SFLOAT` with `EXTENDED_SRGB_LINEAR_EXT`.
  - Changing mode rebuilds the render pass and the pipelines (egui
    included); add a rebuild path.
- **Settings.** `hdr.mode` (off, hdr10, scrgb), `paper_white_nits`
  (default 200), `peak_nits` (default 1000), and `mask_headroom` (the
  share of the peak that masks, scanlines and the beam may use).
- **Detection.** Vulkan and winit report no luminance, and on
  Mesa/Wayland a listed HDR format does not prove HDR is active, so the
  mode is **opt-in** (default off). A calibration screen shows a
  near-peak patch and a paper-white patch.
- **Encode (P6).**
  - Linear light, scaled so SDR white = paper white.
  - HDR10: BT.709 to BT.2020 primaries (the standard matrix), divide by
    10,000 nits, PQ curve.
  - scRGB: linear BT.709 x (paper white / 80).
- **Masks in HDR.** With headroom `H = peak / paper white`, the mask's
  lit subpixels are boosted by up to `1 / mask average` without clipping
  while `H` allows. This is Megatron's idea, implemented our way: no
  mask-policy compromise, no bloom needed.
- **The UI.**
  - egui draws into an SDR `ui` image (RGBA8, as today).
  - P6 composites it over the picture at paper white, with premultiplied
    alpha in linear light. egui is never drawn into PQ directly, where
    its blending and its white would both be wrong.
- **Metadata.** Mastering luminance with min < max always: one
  driver/compositor pair kills clients that send min = max [M49]. MaxCLL
  is the peak setting.
- **Platforms.**
  - Linux Wayland: Mesa 25.1+ or NVIDIA 595+, with KWin, GNOME 48+ or
    sway 1.12.
  - Windows with HDR on.
  - macOS through MoltenVK (to test).
  - Hidden on X11 and in the web port.
- **With rolling scan.** The beam simulator's authors recommend SDR
  (banding in HDR modes) [M2]. Allow the combination, but label it
  experimental.

### 11.10 Bezel, reflections, glare

All procedural, our own design, no images:

- **Layout.** In play mode and fullscreen, the letterboxed picture area
  is split into an outer cabinet and an inner screen, with margins as a
  fraction of size per style (portable: thick and rounded; TV: wide
  frame; monitor: thin). In the studio the bezel is off by default
  (screen space is precious).
- **Shape.** Signed-distance rounded rectangles for the screen opening
  and the cabinet, with an inward bevel between them. The surface is
  matte plastic: a base colour per style, a little noise and a simple
  top light.
- **Reflection on the bevel.**
  - Build a mip chain of `tube` (1/2, 1/4, 1/8, 1/16) with blits.
  - For a bevel pixel, mirror its position across the nearest screen
    edge.
  - Sample a mip level that grows with the distance from the edge.
  - Weight by a falloff and the bevel's glossiness (`reflection`).
- **Glass glare.** A static soft highlight (an elliptical gradient,
  upper left) of strength `glare`, plus `ambient` on the glass (11.6).
- **Ambient light** (optional). The cabinet and the window background
  take a dim tint from the picture's edge colours (the smallest mip),
  with temporal smoothing that resets on a large change.
- **Cost.** Bevel pixels only (scissor plus SDF discard), 4-8 taps each,
  plus the mip chain. About 0.1-0.3 ms at 1080p and 0.4-1.0 ms at 4K on
  the reference iGPU.
- **Screenshots** keep using the emulator framebuffer. The GPU read-back
  (`-gpu.png`) includes the bezel when it is on.

### 11.11 GPU cost budget

**Reference iGPU:** Intel Iris Xe (96 EU) or Radeon 680M class, about
1 TFLOP/s achieved, 50-90 GB/s shared memory.

**How the numbers were estimated.** Per-pass instruction and fetch
counts, cross-checked against the one published table
(320x240 -> 2880x2160 on an RX 9060 XT [S30]):
- a zfast-class single pass takes 0.33 ms there;
- crt-easymode 0.61 ms;
- crt-guest-advanced 1.94 ms.

Scale those by about 8-10 for the reference iGPU. All figures are
estimates until unit D0 measures them.

| Pass | Rate | 1080p | 4K |
|---|---|---|---|
| Upload (today) | per present | 0.02 ms | 0.02 ms |
| P1 signal, composite / RGB | per emulated frame | 0.1-0.3 / < 0.05 | same (resolution-independent) |
| P2 history | per emulated frame | < 0.05 | same |
| P3 halation | per emulated frame | < 0.05 | same |
| P4 beam simulation | per refresh | < 0.05 | same |
| P5 tube | per present, or per refresh with rolling scan | 0.6-1.1 | 2.5-4.5 |
| + convergence | | +0.2-0.4 | +0.8-1.6 |
| P6 compose (bezel with mips, HDR, UI layer) | per present | 0.2-0.5 | 0.8-2.0 |
| Today's CRT filter, for comparison | per present | 0.6-1.0 | 2.5-4 |
| Today's PAL filter, for comparison | per present | 2-3 | 7-12 |

**Budget** (display work per 20 ms emulated frame, reference iGPU):
- **1080p:** at most **2 ms**. Met by every preset, including PAL v2
  with convergence.
- **4K:** at most **6 ms**. Met without bezel, or with bezel but without
  convergence. The pro-monitor preset at 4K with bezel and HDR is near
  the limit.
- **Rolling scan:** the tube must fit within half a refresh period.
  - 1080p at 240 Hz: 1.1 ms against 2.1 ms. Fine.
  - 4K at 120 Hz: 4.5 ms against 4.2 ms. Borderline; use the cached
    tube.
  - 4K at 240 Hz: discrete GPUs only, or the cached tube.
- **Floor iGPU** (Intel UHD 620, about a quarter of the reference):
  1080p presets with convergence and bezel off (a "Lite" switch); no
  rolling scan above 1080p.
- **Discrete GPUs** (the user's RX 9070 XT): every combination, including
  4K at 240 Hz with HDR, should stay well under 1 ms per refresh.

The PAL filter gets **cheaper** under this design; the CRT filter stays
about the same.

### 11.12 Configuration

New fields have defaults, as the config module requires. Two existing
fields change type:
- `curvature: bool` becomes `f32`: `true` maps to 1.0, today's amount.
- `vignette: bool` becomes `f32`: `true` maps to 0.6.

A custom serde deserialiser accepts both forms, with a migration test.
`pal.colour_bleed` and `pal.rf` keep their meaning.

**`[video.signal]`:**
- `path`: rgb, composite or rf. `filter = "crt"` implies rgb and
  `filter = "pal"` implies composite (or rf when `rf > 0`), so old files
  keep their look.
- `subcarrier: bool`; `decoder`: notch or comb; `delay_line: bool`.
- `luma_mhz`, `normal_level`, `crt_gamma`.
- `brightness`, `contrast`, `saturation`, `sharpness`.
- `noise`, `ghost`, `ghost_px`, `hum`.
- `jail_bars`, `audio_crosstalk`, `uv_bias`.
- `crawl_step`: the 48K per-frame phase step; default 0.48; a
  per-machine look.

**`[video.crt]` additions:**
- `beam_min`, `beam_max`.
- `mask_tvl`: 0 means today's fixed 3-pixel mask. `mask_layout`.
  `mask_policy`.
- `halation`, `halation_radius`, `raster_bloom`.
- `curvature_shape`, `corner_radius`, `overscan`.
- `convergence`, `misconvergence`.
- `damper_wires`, `ambient`.
- `persistence`, `persistence_ms`.

**`[video.motion]`:**
- `flicker_blend`: off, auto or always; default auto.
- `mode`: off, bfi or rolling; default off.
- `gain`: 0.5-0.8.
- `judder`: off or blend.

**`[video.hdr]`:** `mode`, `paper_white_nits`, `peak_nits`,
`mask_headroom`.

**`[video.bezel]`:** `style` (none, portable, tv or monitor),
`reflection`, `glare`, `ambient_light`.

**`video.preset`:** the preset name, or "custom".

**Web port.** It reads the same fields where it supports them and ignores
the rest.

---

## 12. Implementation plan

**Status.** A candidate stage. The brief named it an S stage; `UPLAN.md`
holds it as U4. Units are named D0-D14 so they fit either. Sizes are
relative: S small, M medium, L large.

**Fitting U4's size.** UPLAN sizes U4 at 2-4. D0-D8 fit that and deliver
summary items 1-5 and 9-10. D9-D14 (motion, HDR, bezel, web, docs) would
be a follow-up stage. **The user decides.**

Every unit ends with the headless goldens (D0) passing or deliberately
updated, the config round-trip tests passing, and a before/after GPU time
in the unit's notes.

| Unit | What | Size | Acceptance |
|---|---|---|---|
| **D0** | **Measure first.** Vulkan timestamp queries around each display pass; "Display GPU ms" in Statistics and in the headless `ferrite-test:` line. A test-pattern set for `--test-pattern`: colour bars, 1-pixel dither, GigaScreen alternation (two frames), 3-colour cycle, a moving sprite on black, a smooth scroll. Headless goldens for every filter at 1080p and 4K. | S | Numbers for today's CRT and PAL on this machine; goldens checked in; no visual change |
| **D1** | **Multipass skeleton.** Offscreen render passes and images, a per-slot parameter uniform buffer, the per-frame record in `FrameInput` (seq, model, flip flag, audio per line, discontinuity), the `sig` and `vis` images, and the tube pass reading `vis`. Today's PAL decode moves into P1 unchanged; today's CRT edge becomes the RGB path. | M | Goldens match today's within a small tolerance; PAL at 4K measurably cheaper; WebGL2 untouched |
| **D2** | **Flicker blending.** Ring of raw frames, A-B-A and 3-cycle detection with an age counter, the 128K flip hint, Off/Auto/Always, reset on discontinuities. | S | Synthetic alternating frames blend to the linear mean; a moving sprite does not smear in Auto; GigaScreen demo goldens |
| **D3** | **Presets and config.** `curvature` and `vignette` become amounts (serde accepts the old bools); the `video.preset` field; preset gallery in the Display menu and settings with headless thumbnails; "Custom (based on ...)". Presets use only the parameters that exist so far and grow with each unit. | S-M | Old config files load unchanged; each preset is one click; tests for migration and round trip |
| **D4** | **Mask v2.** `mask_tvl` and the per-period stripe rule, slot and shadow vertical periods, `mask_layout` (rgb, bgr, mono), `mask_policy`, damper wires, honest fallback messages. | S-M | Flat-field average brightness within 2 % for every type and period; no moiré at 1080p, 1440p or 4K in curvature goldens |
| **D5** | **Beam and light.** `beam_min`/`beam_max`, the beam integrated over the pixel footprint, P3 halation, glow as redistribution, raster bloom. | S | Even scanlines at non-integer scales (variance test on a flat field); halation cost under 0.1 ms in D0's counter |
| **D6** | **Geometry and room.** Curvature amount and shape, corner radius, overscan, convergence and edge misconvergence, ambient light on the glass, vignette amount. | S-M | Geometry goldens; convergence off costs nothing |
| **D7** | **PAL TV v2.** Subcarrier encode and decode at 4x, per-model clock relations (48K drift, 128K locked), notch and comb decoders, PAL-D/PAL-S, MHz bandwidths, TV controls, `normal_level`/`crt_gamma`, RF ghost, band-limited noise and hum, jail bars, 128K audio crosstalk, Issue 1-2 U/V bias, `rf` as a macro. | L | 128K pattern identical across frames; 48K pattern moves at the set rate; 1-pixel dither shows cross-colour in composite but not RGB; a CPU reference of the encoder and decoder in Rust unit tests matches the shader within tolerance |
| **D8** | **Persistence.** Per-channel, time-based trail image. | S | Decay to 10 % at `persistence_ms` measured on a single flash; no change when off |
| **D9** | **Motion v1.** BFI and rolling scan at integer ratios (100/150/200 Hz) on display sync. Per-vblank present path that reuses the previous egui meshes when the UI has not changed; anti-retention cadence swap; missed-vblank counter (present_wait where available); automatic disable rules; flicker warning. | M | Per-row energy summed over a frame equals `gain x L` (CPU reference test); no missed vblanks at 1080p/200 Hz on this machine in a 10-minute run |
| **D10** | **Motion v2.** Fractional display sync (120/144/165/240 Hz); `VK_EXT_present_timing` via ash master or a small loader (decide); VRR detection and VRR pacing; the 50-on-60 judder blend; the cached-tube mode. | M-L | Smooth 50.08 Hz on a VRR display (present intervals 19.97 ms +- 1 ms); rolling scan at 240 Hz with fewer than 1 missed vblank per minute |
| **D11** | **HDR.** Colour-space extension, HDR10 and scRGB formats, render-pass and pipeline rebuild on toggle, P6 encode, egui into the `ui` layer, metadata (min < max), settings and calibration screen; hidden on X11. | L | PQ code value for paper white matches the formula; UI looks identical in SDR and HDR at paper white; tested on KWin and Windows |
| **D12** | **Bezel.** Procedural styles, bevel reflection from the `tube` mips, glare, ambient light; play and fullscreen only by default. | M | Cost within 11.11; screenshots with and without bezel |
| **D13** | **Web port parity.** WebGL2 versions of P1-P3, flicker blend, mask v2, beam and halation changes, presets (no HDR, no rolling scan). | M | Web goldens (headless browser) for the presets the web supports |
| **D14** | **User documentation.** A display guide: presets, what each control does, monitor advice (choose 100/200 Hz modes, VRR, HDR setup, OLED and BGR mask layout), flicker safety. | S | Reviewed against the UI |

**Unit status (U4.1, 2026-12-08).** D0-D8 done (U4). **D9 done**,
**D12 done**, **D14 done** (`docs/studio/DISPLAY-GUIDE.md`); D9 and D12
are checked headless only (logic, timing models with fake clocks, GPU
read-backs), and D9 still needs the user's 100/120/144 Hz or faster
monitor (section 14, D9). **D10, D11 and D13 are not started.**

**Order.** D0 -> D1 -> D2 -> D3 -> D4 -> D5 -> D6 -> D8 -> D7, then
D9 -> D11 -> D10 -> D12 -> D13 -> D14.
- D7 comes after the cheap visible wins because it is the largest unit.
- D11 comes before D10 because D10 depends on an `ash` decision.

**Risks.**
- `ash`: the released crate lacks `VK_EXT_present_timing`; we need a git
  dependency or a small loader.
- Wayland: VRR cannot be requested by the client, and HDR-format listing
  does not prove HDR is active.
- egui in HDR (solved by the UI layer).
- LCD retention with BFI (mitigated by the anti-retention swap).
- Flicker sensitivity (a warning, and off by default).
- The web port drifting from the desktop.

---

## 13. References

Accessed 2026-12-06/07. Three research passes read these sources; the
author re-checked the beam simulator's licence and method, Mesa 26.1's
present-timing entry and crt-beans' licence directly.

### Shader families [S]

- S1. libretro slang-shaders: https://github.com/libretro/slang-shaders
- S2. crt-royale: https://github.com/libretro/slang-shaders/tree/master/crt/shaders/crt-royale (README.TXT, LICENSE.TXT)
- S3. crt-royale documentation: https://docs.libretro.com/shader/crt_royale/ ; moiré discussion: https://forums.libretro.com/t/shader-curvature-and-moire/16174
- S4. crt-guest-advanced: https://github.com/libretro/slang-shaders/tree/master/crt/shaders/guest
- S5. guest README_old: https://raw.githubusercontent.com/libretro/slang-shaders/master/crt/shaders/guest/advanced/README_old
- S6. Lottes shaders: https://github.com/libretro/slang-shaders/tree/master/crt/shaders (crt-lottes.slang, crt-lottes-fast.slang, lottesRVM.slang, crt-lottes-multipass/)
- S7. crt-geom and geom-deluxe: https://github.com/libretro/slang-shaders/tree/master/crt/shaders (crt-geom.slang, geom-deluxe/)
- S8. crt-easymode: https://github.com/libretro/slang-shaders/tree/master/crt/shaders (crt-easymode.slang, crt-easymode-halation/)
- S9. crt-hyllian: https://github.com/libretro/slang-shaders/tree/master/crt/shaders/hyllian
- S10. zfast-crt: https://github.com/libretro/slang-shaders/tree/master/crt/shaders/zfast_crt
- S11. crt-pi: https://github.com/libretro/slang-shaders/blob/master/crt/shaders/crt-pi.slang
- S12. crt-consumer: https://github.com/libretro/slang-shaders/blob/master/crt/shaders/crt-consumer.slang
- S13. newpixie-crt: https://github.com/libretro/slang-shaders/tree/master/crt/shaders/newpixie
- S14. crtemu.h: https://raw.githubusercontent.com/mattiasgustavsson/libs/main/crtemu.h
- S15. crt-1tap: https://github.com/libretro/slang-shaders/tree/master/crt/shaders/crt-Ntap
- S16. gtu-v050: https://github.com/libretro/slang-shaders/tree/master/crt/shaders/gtu-v050
- S17. crt-beans: https://github.com/aduffey/crtsim (MIT, (c) 2024 Andrew Duffey) and https://raw.githubusercontent.com/libretro/slang-shaders/master/crt/shaders/crt-beans/docs/parameters.md
- S18. MAME HLSL: https://github.com/libretro/slang-shaders/tree/master/crt/shaders/mame_hlsl ; https://docs.mamedev.org/advanced/hlsl.html
- S19. Cathode Retro: https://github.com/DeadlyRedCube/Cathode-Retro ; https://cathoderetro.com/docs/how/faking-crt.html
- S20. pal-r57shell and pal shaders: https://github.com/libretro/slang-shaders/tree/master/pal
- S21. svofski CRT / pal-singlepass: https://github.com/svofski/CRT
- S22. NTSC shaders: https://github.com/libretro/slang-shaders/tree/master/ntsc
- S23. Mega Bezel README: https://raw.githubusercontent.com/libretro/slang-shaders/master/bezel/Mega_Bezel/README.md
- S24. Mega Bezel upstream: https://github.com/HyperspaceMadness/Mega_Bezel
- S25. koko-aio: https://github.com/kokoko3k/koko-aio-slang (LICENSE, README.md, docs-ng.md)
- S26. Sony Megatron (slang): https://github.com/libretro/slang-shaders/tree/master/hdr (shaders/include/sony_megatron_v1.h, parameters.h)
- S27. Sony Megatron (ReShade) and thread: https://github.com/MajorPainTheCactus/SonyMegatron-ReShade ; https://forums.libretro.com/t/sony-megatron-colour-video-monitor/36109
- S28. ReShade ports: https://github.com/akgunter/crt-royale-reshade ; https://github.com/Jobima1st/CRT-Guest-ReShade ; https://github.com/Matsilagi/RSRetroArch ; https://raw.githubusercontent.com/crosire/reshade/main/LICENSE.md
- S29. Jetson Nano shader load comparison: https://forums.libretro.com/t/post-crt-shader-benchmark-comparisons/26690
- S30. crt-beans thread with timings: https://forums.libretro.com/t/crt-beans-feedback-and-updates/44500?page=6
- S31. ntsc-rs: https://github.com/valadaptive/ntsc-rs
- S32. librashader: https://github.com/SnowflakePowered/librashader
- S33. CRT shader masks (filthypants blog): https://filthypants.blogspot.com/2020/02/crt-shader-masks.html
- S34. libretro CRT shader docs: https://docs.libretro.com/shader/crt/
- S35. hunterk subpixel masks: https://github.com/libretro/slang-shaders/blob/master/include/subpixel_masks.h

### Motion, HDR, resolution, presentation [M]

- M1. CRT beam simulator: https://github.com/blurbusters/crt-beam-simulator
- M2. Its reference shader: https://raw.githubusercontent.com/blurbusters/crt-beam-simulator/main/crt-simulator.glsl
- M3. Its issue 4: https://github.com/blurbusters/crt-beam-simulator/issues/4
- M4. libretro blog on BFI and sub-frames: https://www.libretro.com/?p=50728
- M5. RetroArch changes: https://raw.githubusercontent.com/libretro/RetroArch/master/CHANGES.md
- M6. RetroArch strings and BFI settings: https://raw.githubusercontent.com/libretro/RetroArch/master/intl/msg_hash_us.h ; https://raw.githubusercontent.com/libretro/RetroArch/master/settings/settings_def_black_frame_insertion.h
- M7. ShaderBeam: https://github.com/mausimus/ShaderBeam
- M8. Blur Busters CRT page: https://blurbusters.com/crt
- M9. Sub-frame BFI shaders: https://github.com/libretro/slang-shaders/tree/master/subframe-bfi
- M10. Strobe crosstalk FAQ: https://www.blurbusters.com/faq/advanced-strobe-crosstalk-faq/
- M11. CRT phosphor research (archived): https://curtpalme.com/forum_archived/crt_phosphor_research_20090315.pdf
- M12. US patent 5825124 (phosphor decay data): https://patents.google.com/patent/US5825124A/en
- M13. guest thread on decay figures: https://forums.libretro.com/t/new-crt-shader-from-guest-crt-guest-advanced-updates/25444/1569
- M14. "Ten years of CRT shaders": https://forums.libretro.com/t/ten-years-of-crt-shaders/22336/4
- M15. guest afterglow passes: https://raw.githubusercontent.com/libretro/slang-shaders/master/crt/shaders/guest/advanced/afterglow0.slang
- M16. Phosphor persistence shader thread: https://forums.libretro.com/t/phosphor-persistence-now-available-to-be-prepended-to-any-presets/48112
- M17. libretro optimal vsync guide: https://docs.libretro.com/guides/optimal-vsync
- M18. winit window docs (exclusive fullscreen on Wayland): https://docs.rs/winit/0.30.13/src/winit/window.rs.html
- M19. AMD LFC (2015): https://www.guru3d.com/articles-pages/radeon-technology-group-tech-update-december-2015,1.html
- M20. MAME command line: https://docs.mamedev.org/commandline/commandline-all.html
- M21. VK_KHR_present_wait2: https://docs.vulkan.org/features/latest/features/proposals/VK_KHR_present_wait2.html
- M22. Mesa release notes: https://docs.mesa3d.org/relnotes/26.1.0.html (also 26.2.0, 25.1.0, 25.3.0, 25.0.0, 24.3.0) ; https://gitlab.freedesktop.org/mesa/mesa/-/raw/main/docs/features.txt
- M23. FIFO latest ready: https://docs.vulkan.org/features/latest/features/proposals/VK_EXT_present_mode_fifo_latest_ready.html ; https://forums.developer.nvidia.com/t/implement-fifo-latest-ready-in-wayland/383407
- M24. Vulkan 1.4.335 news; Android frame pacing: https://www.linux.org/threads/phoronix-vulkan-1-4-335-released-with-the-very-notable-vk_ext_present_timing.59324/latest ; https://developer.android.com/games/develop/vulkan/frame-pacing-extensions
- M25. VK_EXT_present_timing proposal: https://docs.vulkan.org/features/latest/features/proposals/VK_EXT_present_timing.html
- M26. VkSwapchainTimingPropertiesEXT: https://docs.vulkan.org/refpages/latest/refpages/source/VkSwapchainTimingPropertiesEXT.html
- M27. VkPresentTimingInfoEXT: https://docs.vulkan.org/refpages/latest/refpages/source/VkPresentTimingInfoEXT.html
- M28. KWin commit-timing and fifo: https://bugs.kde.org/show_bug.cgi?id=513283 ; https://bugs.kde.org/show_bug.cgi?id=491219
- M29. Mutter 50 VRR: https://phoronix.com/news/mutter-50-vrr-deadline
- M30. ash and winit crates: https://crates.io/crates/ash ; https://raw.githubusercontent.com/ash-rs/ash/master/ash/Cargo.toml ; https://crates.io/crates/winit
- M31. KWin VRR bugs: https://bugs.kde.org/show_bug.cgi?id=477016 ; https://bugs.kde.org/show_bug.cgi?id=484358
- M32. GNOME 50: https://omgubuntu.co.uk/2026/03/gnome-50-released
- M33. sway output manual: https://raw.githubusercontent.com/swaywm/sway/master/sway/sway-output.5.scd
- M34. FreeSync on Linux: https://lpc.events/event/5/contributions/331/attachments/424/675/HarryWentland-Freesync-20191003.pdf ; https://www.linuxreviews.org/HOWTO_enable_Adaptive_Vertical_Sync_(Freesync)_on_AMD_GPUs
- M35. mGBA core options: https://raw.githubusercontent.com/libretro/mgba/master/src/platform/libretro/libretro_core_options.h
- M36. Genesis Plus GX core options: https://raw.githubusercontent.com/libretro/Genesis-Plus-GX/master/libretro/libretro_core_options.h
- M37. Motion blur shaders: https://github.com/libretro/slang-shaders/tree/master/motionblur
- M38. ZEsarUX features: https://raw.githubusercontent.com/chernandezba/zesarux/master/src/FEATURES
- M39. GigaScreen no-flick plugin: https://dotkoval.itch.io/gigascreen-no-flick-render-plugin
- M40. Brightness measurements: https://forums.libretro.com/t/guest-advanced-4k-hdr1000-experiments/48725/22 ; https://forums.libretro.com/t/the-guest-advanced-100-mask-strength-thread/37311/64
- M41. guest deconvergence and main pass: https://raw.githubusercontent.com/libretro/slang-shaders/master/crt/shaders/guest/advanced/deconvergence.slang
- M42. koko-aio docs: https://raw.githubusercontent.com/kokoko3k/koko-aio-slang/main/docs-ng.md
- M43. Megatron parameters: https://raw.githubusercontent.com/libretro/slang-shaders/master/hdr/shaders/include/parameters.h
- M44. Megatron thread: https://forums.libretro.com/t/sony-megatron-colour-video-monitor/36109
- M45. Megatron on WOLED: https://forums.libretro.com/t/sony-megatron-colour-video-monitor/36109?page=117
- M46. RetroArch HDR menu strings: see M6
- M47. VkColorSpaceKHR: https://docs.vulkan.org/refpages/latest/refpages/source/VkColorSpaceKHR.html
- M48. Mesa WSI (Wayland, X11): https://gitlab.freedesktop.org/mesa/mesa/-/raw/main/src/vulkan/wsi/wsi_common_wayland.c ; .../wsi_common_x11.c
- M49. HDR metadata crash report: https://forums.developer.nvidia.com/t/610-43-02-invalid-hdr-metadata-min-lum-max-lum-passed-through-to-wayland-compositor-unfiltered-causing-client-termination-system-wide-hdr-also/374323
- M50. color-management-v1 protocol: https://gitlab.freedesktop.org/wayland/wayland-protocols/-/raw/main/staging/color-management/color-management-v1.xml
- M51. Collabora on Wayland colour management: https://www.collabora.com/news-and-blog/news-and-events/12-years-of-incubating-wayland-color-management.html
- M52. wayland-protocols 1.47: https://phoronix.com/news/Wayland-Protocols-1.47
- M53. KWin HDR blending: https://planet.kde.org/xavers-blog-2024-11-01-hdr-and-color-management-in-kwin-part-4-nonlinear-blending
- M54. GNOME colour management: https://www.phoronix.com/news/GNOME-wp_color_management_v1
- M55. sway 1.12: https://phoronix.com/news/sway-1.12-released
- M56. VK_hdr_layer and Arch HDR wiki: https://github.com/Zamundaaa/VK_hdr_layer ; https://wiki.archlinux.org/title/HDR
- M57. NVIDIA Vulkan HDR: https://forums.developer.nvidia.com/t/vulkan-extensions-needed-for-hdr-is-missing/334268?page=2
- M58. NVIDIA 610.43.02: https://download.nvidia.com/XFree86/Linux-x86_64/610.43.02/README/wayland-issues.html
- M59. MoltenVK colour spaces: https://www.lunarg.com/?p=2712
- M60. winit display colour issue: https://github.com/rust-windowing/winit/issues/4131
- M61. Megatron v1 mask tables: https://raw.githubusercontent.com/libretro/slang-shaders/master/hdr/shaders/include/sony_megatron_v1.h
- M62. crt-royale docs (see S3)
- M63. Mega Bezel README (see S23)
- M64. Mega Bezel STD preset: https://raw.githubusercontent.com/libretro/slang-shaders/master/bezel/Mega_Bezel/Presets/Base_CRT_Presets/Root_Presets/MBZ__3__STD__GDV.slangp
- M65. koko-aio repository (see S25)

### The Spectrum's video [Z]

- Z1. ZX Spectrum 48K Service Manual: https://spectrumcomputing.co.uk/pub/sinclair/technical-docs/ZXSpectrum48K_ServiceManual.pdf
- Z2. ZX Spectrum 128K Technical Manual: https://spectrumcomputing.co.uk/pub/sinclair/technical-docs/ZXSpectrum128K_TechnicalManual.pdf
- Z3. Pinouts: https://www.worldofspectrum.org/faq/reference/pinouts.htm
- Z4. Chris Smith on the ULA's colour encoding: https://worldofspectrum.org/forums/discussion/24446/redirect/p1
- Z5. ZX Spectrum graphic modes: https://en.wikipedia.org/wiki/ZX_Spectrum_graphic_modes
- Z6. Sinclair Wiki, 16K/48K: https://sinclair.wiki.zxnet.co.uk/wiki/ZX_Spectrum_16K/48K
- Z7. Sinclair Wiki, 128: https://sinclair.wiki.zxnet.co.uk/wiki/ZX_Spectrum_128
- Z8. ULA netlist (emu-russia): https://github.com/emu-russia/ula (specs/ula-modules.md, specs/ula-signals.en.md)
- Z9. Sync analysis: https://github.com/tulinmola/colophon-emulator/issues/21
- Z10. Spectrum hardware notes: https://k1.spdns.de/Develop/Projects/zxsp/Info/Hardware/zx%20sp%20hardware%20infos.txt
- Z11. LM1889 datasheet: https://www.electrokit.com/upload/product/11081/110816/LM1889.pdf
- Z12. Jail bars: https://spectrumforeveryone.com/?p=1081
- Z13. Colour adjustment, Issues 1-2: https://spectrumforeveryone.com/?p=90
- Z14. Composite mod: https://spectrumforeveryone.com/?p=83
- Z15. +2A/+3 composite: https://spectrumforeveryone.com/?p=245
- Z16. 128K SCART: https://spectrumforeveryone.com/?p=93
- Z17. 128K video encoder: https://www.spectrumforeveryone.com/?p=59
- Z18. Compatibility and clocks: https://www.spectrumforeveryone.com/?p=464
- Z19. 128K video fixes and cables (Versteeg): https://www.spectrumforeveryone.com/wp-content/uploads/2025/12/ZX-Spectrum-128K-video-fixes-and-video-cables.pdf
- Z20. Spectrum video mods: https://blog.retroleum.co.uk/electronics-articles/repairing-a-zx-spectrum/spectrum-video-mods/
- Z21. +3 composite output: https://secarica.ro/en/zx-zone/plus3-hardware/composite-video-output
- Z22. comp.sys.sinclair on RF and composite: https://groups.google.com/g/comp.sys.sinclair/c/lGhHbD3VlyM
- Z23. Composite on LCD vs CRT (snippet only): https://www.spectrumcomputing.co.uk/forums/viewtopic.php?p=70764
- Z24. FPGA component video for the Spectrum: https://hackaday.com/2020/05/25/fpga-raises-component-video-from-a-sinclair-zx-spectrum
- Z25. RGBtoHDMI: https://github.com/hoglet67/RGBtoHDMI/wiki
- Z26. Visible area on CRTs: https://forums.libretro.com/t/achieving-correct-resolution-for-microcomputer-cores-on-crt-tvs/42878
- Z27. Spectrum palette (Lospec): https://lospec.com/palette-list/zx-spectrum
- Z28. Fuse palette: https://sources.debian.org/src/fuse-emulator/1.6.0%2Bdfsg1-2/ui/gtk/gtkdisplay.c
- Z29. Fuse display size: https://sources.debian.org/src/fuse-emulator/1.6.0%2Bdfsg1-2/display.h
- Z30. PAL: https://en.wikipedia.org/wiki/PAL
- Z31. Broadcast television systems: https://en.wikipedia.org/wiki/Broadcast_television_systems
- Z32. Dot crawl: https://en.wikipedia.org/wiki/Dot_crawl
- Z33. Overscan: https://en.wikipedia.org/wiki/Overscan
- Z34. PAL video encoding (C64 decoder notes): https://www.csse.canterbury.ac.nz/greg.ewing/c64_pal_decoder/PAL/PAL-Video-Encoding.html
- Z35. 50 Hz dot clock rates: https://pineight.com/mw/page/50_Hz_dot_clock_rates.xhtml
- Z36. Emulator evaluation tools (CPC wiki): https://cpcwiki.eu/index.php/Emulator_evaluation_tools
- Z37. Hum bar: https://en.wikipedia.org/wiki/Hum_bar

### Emulators and hardware [E]

- E1. Spectaculator TV display: https://www.spectaculator.com/docs/spectaculator/9.1/display/tv/about.html
- E2. GigaScreen no-flick plugin: https://dotkoval.itch.io/gigascreen-no-flick-render-plugin
- E3. ZEsarUX features: https://raw.githubusercontent.com/chernandezba/zesarux/master/src/FEATURES
- E4. Retro Virtual Machine changelog: https://retrovirtualmachine.org/changelog
- E5. SpecIde: https://github.com/MartianGirl/SpecIde
- E6. Clock Signal: https://raw.githubusercontent.com/TomHarte/CLK/main/README.md
- E7. Spectral: https://github.com/r-lyeh/Spectral
- E8. Fuse manual: https://dyn.manpages.debian.org/testing/fuse-emulator-common/fuse.1
- E9. x128 display options: https://x128.speccy.cz/x128wip/instructions/f11menu/shift_f11menu.htm
- E10. Spectrum Next HDMI on KS2: https://www.specnext.com/hdmi-for-ks2-machines/
- E11. Spectrum Next registers: https://www.specnext.com/tbblue-io-port-system/
- E12. Next COPPER timing notes: https://www.shot.org/mirrors/z88/git/z88dk/techdocs/targets/zx-next/COPPER-v0.1c.TXT
- E13. "The Spectrum" manual: https://spectrumcomputing.co.uk/zxdb/sinclair/entries/1001186/SpectrumThe(EN)_Scan.pdf
- E14. VGC review: https://www.videogameschronicle.com/review/the-spectrum/
- E15. PCGH review: https://www.pcgameshardware.de/Retrospektive-Thema-214694/Tests/The-Spectrum-Gaming-Konsole-Heimcomputer-Review-1478027/2/
- E16. Time Extension review: https://timeextension.com/reviews/the-spectrum-does-sir-clive-sinclairs-legacy-proud
- E17. Retro Dodo review: https://retrododo.com/the-spectrum-review/
- E18. GamesRadar review (search snippet only): https://www.gamesradar.com/hardware/retro/the-spectrum-white-edition-review/

---

## 14. Progress

U4 (units D0-D8) was built in the order of section 12; all nine units
are done (D7 with leftovers, listed in its notes). U4.1 (2026-12-08) did
D9, D12 and D14 (notes at the end of this section); D10, D11 and D13 are
not started.
This section is the resume point: what is done, how it was checked, and
what is left.

**How to check a unit.**
- Goldens: `cargo test golden` in `crates/ferrite` renders every case off
  screen and compares it with `crates/ferrite/goldens/display/*.png`
  (three 320x180 crops per case: the picture's top-left corner, the
  checkerboard and lines, the bright bars). `FERRITE_UPDATE_GOLDENS=1`
  rewrites them; a failing case leaves its render and a difference image
  in `$OUT_DIR/goldens-out/`. The code is `src/video/golden.rs`.
- GPU time: `ferrite --headless --frames 240 --size 3840x2160 --filter crt
  --test-pattern` prints `display_gpu_ms_avg`, `signal_gpu_ms_avg` (upload,
  clear and the signal-rate passes) and `tube_gpu_ms_avg` on its
  `ferrite-test:` line. Statistics shows "gpu time" for the display.
- Test patterns: `--pattern NAME` with `--headless` (bars, dither,
  gigascreen, cycle3, sprite, scroll, flash, flat, lines, ink;
  `src/video/patterns.rs`). `--look NAME` applies a preset.

All GPU times below are on this machine (RX 9070 XT, Mesa), 240 frames of
the bars pattern, averaged; they are far below the reference iGPU's.

### D0: measure first (done)

- `src/video/timing.rs`: three timestamp queries per frame in flight,
  read when the slot's fence has signalled (no stall).
- Statistics overlay: "gpu time N ms for the display filter".
- Headless `ferrite-test:` line: `display_gpu_ms_avg` and its two parts.
- Test patterns and `--pattern`; `--test-pattern` is unchanged.
- Goldens for the four filters at 1080p and 4K, plus CRT with curvature,
  vignette and slot mask, and PAL with a shadow mask and bleed 2.
- No visual change (the goldens were written before any shader changed).

Today's filters (ms of GPU time per present):

| Filter | 1080p | 4K |
|---|---|---|
| Smooth | 0.035 | 0.073 |
| CRT | 0.135 | 0.437 |
| PAL TV | 0.214 | 0.789 |

### D1: multipass skeleton (done)

- `src/video/display.rs`: one descriptor set layout for every pass
  (`shaders/tv.glsl`: binding 0 the newest raw frame, 1 the parameter
  buffer `TvParams`, 2 the raw ring, 3 the decoded ring, 4 trail, 5 vis,
  6 halo), a per-slot uniform buffer, offscreen render passes, and
  `SignalImages` (raw ring of 4 frames, decoded images at signal width).
- Upload only when the frame is new (`FrameMeta.seq` when the caller
  knows it, as headless does; otherwise a 64-bit hash of the pixels, as
  the app does). History is single, not per frame in flight.
- P1 (`shaders/signal.frag`) runs when the frame is new or a parameter
  changed. RGB: the framebuffer through the CRT's 2.4 gamma, one sample
  per texel; the tube draws today's sharp edge from two texels, so CRT
  matches D0's goldens exactly. PAL TV: today's YUV decode moved here
  unchanged, at **8 samples per Spectrum pixel** (4 gave errors up to 2 %
  of full scale on a one-pixel checkerboard after the tube's linear
  interpolation; 8 gives a mean of 0.43/255 against D0's goldens, which
  the PAL cases now allow, `PAL_V1` in `golden.rs`).
- One tube shader (`shaders/tube.frag` + `crt_main.glsl`) for CRT and PAL;
  `crt.frag` and `pal.frag` are gone. Sharp and Smooth are unchanged.
- `FrameInput` gained `meta: FrameMeta` (seq, discontinuity); `app.rs`
  passes the default (one added line).
- `build.rs` compiles `tube.frag` and `signal.frag` and recompiles every
  shader when any of `common.glsl`, `crt_main.glsl`, `tv.glsl` changes.
  (`pal.frag` was missing from its list before; its `.spv` was stale-safe
  only because it never changed.)

| Filter | 1080p before / after | 4K before / after |
|---|---|---|
| Smooth | 0.035 / 0.031 | 0.073 / 0.075 |
| CRT | 0.135 / 0.132 | 0.437 / 0.426 |
| PAL TV | 0.214 / 0.165 | 0.789 / 0.428 |

The PAL tube now costs the same as the CRT's; its decode (P1, about
0.04 ms here) runs once per emulated frame.

### D2: flicker blending (done)

- `[video.motion] flicker_blend = "off" | "auto" | "always"`. A config file
  from before the setting reads as **off** (its old look); a new user
  (no config file) gets **auto**, as section 10.3 asks of the Clean modern
  preset. `src/video/settings.rs` holds the new setting types.
- P2a `shaders/detect.frag`, once per raw texel: a texel flickers when it
  changed since the last frame and its 3x3 neighbourhood repeats with
  period 2 over the last 4 raw frames (A-B-A-B), or with period 3 (the
  frame three back equals this one, the two between differ). The state
  (age, kind) lives in a small image at framebuffer size, ping-pong; the
  age falls by 1/8 per frame. The neighbourhood test was needed: a sprite
  with 2-pixel stripes moving 2 pixels a frame really is A-B-A-B at single
  pixels (the `sprite` pattern has one, and the first version smeared it).
- P2 `shaders/history.frag`, at signal resolution: a sample blends when a
  raw texel within the decoder's reach flickers (3 texels each side and the
  line above for PAL, the texel itself for RGB); two-frame flicker shows
  the mean of the two newest decoded frames, three-frame cycles the mean
  of three, in linear light; full for 6 frames after the last detection,
  then fading out over 2. Always: the mean of the two newest everywhere.
  Sharp and Smooth read P2's output gamma-encoded, exactly like a raw frame.
- The decoded ring is 3 deep only while blending is on (else 1), with
  `vis`, two trails and two flicker-state images; history is cleared by
  `FrameMeta.discontinuity` (headless sets it on frame 0; the app does not
  pass one yet) and needs 4 frames before it blends.
- Not done: the 128K screen-flip hint (the emulator does not publish it;
  the per-pixel detection covers bank-flipping GigaScreen anyway).
- Tests (`golden.rs`): `flicker_blends_to_the_linear_mean` (every cell of
  the GigaScreen pattern equals the linear-light mean of its two colours,
  within 1/255, in Auto and Always; Off shows the newest frame; the
  three-colour cycle equals the mean of red, green and blue),
  `moving_sprite_does_not_smear` (sprite and scroll identical with Auto
  and Off after 6, 11 and 17 frames), and goldens `gigascreen-*-auto`,
  `cycle3-crt-auto`.

GPU time with the GigaScreen pattern, blending off / auto (ms):

| Filter | 1080p | 4K |
|---|---|---|
| Smooth | 0.030 / 0.054 | 0.073 / 0.097 |
| CRT | 0.132 / 0.145 | 0.415 / 0.430 |
| PAL TV | 0.164 / 0.229 | 0.440 / 0.521 |

### D3: presets and config (done)

- `crt.curvature` and `crt.vignette` are amounts. Old files' `true` reads
  as 1.0 and 0.6, `false` as 0 (`settings::amount_or_switch`). All the
  newer settings of 11.12 exist in `config.rs` (`[video.crt]` additions,
  `[video.signal]`, `[video.motion]`, `video.preset`), each defaulting to
  the older picture. Exception: `signal.path` is not stored; the filter
  decides it (`crt`: RGB, `pal`: composite, aerial when `pal.rf` > 0), as
  11.12 already implies, so no file can contradict itself.
- `src/video/presets.rs`: nine presets (section 10, plus `aperture-tv`,
  the Trinitron-style TV the user asked for). `video.preset` names the
  last one chosen; the look "is" that preset while applying it again would
  change nothing, otherwise "Custom (based on ...)". An old file has an
  empty name and shows "Your own settings"; a new user gets `clean`, which
  is exactly today's default picture plus flicker blending (D2).
  A preset keeps what belongs to the user's display, not the period look
  (`mask_layout`, `mask_policy`, `even_scanlines`), and leaves settings
  its path does not use (PAL settings under an RGB preset).
- The presets already carry every value of section 10; the parts that
  later units implement (mask pitch, beam, halation, shape, convergence,
  wires, ambient, persistence, subcarrier, MHz) take effect with them, so
  the preset goldens change deliberately in D4-D8.
- TV controls (brightness, contrast, saturation, `crt_gamma`) work now in
  P1 for both paths, because the Trinitron-style TV is "a little brighter
  and more contrasty" than the family TV. At their defaults the signal
  passes bit for bit (the goldens did not move).
- UI (`src/ui/display.rs`; `ui/mod.rs` only calls it): the Video menu
  has "Presets: <name>" under Filter and Picture settings (was "Look:
  <name>" at the top; moved and renamed at the user's request,
  2026-12-07), the gallery (thumbnail, name, a tooltip
  saying what it looks like and when you'd want it, "Back to <preset>"
  when edited). "Picture settings" replaces the PAL and CRT submenus:
  Connection, Screen and Motion groups; settings that don't apply are
  disabled with the reason and a one-click "Use CRT / PAL TV".
- `--look NAME` applies a preset for the session (before `--filter` and
  the other display options; not saved).
- Thumbnails: `assets/looks/<id>.png`, 192x108, the 1080p render of the
  `bars` pattern reduced 10x; `preset_thumbnails` checks them and
  `FERRITE_UPDATE_GOLDENS=1` rewrites them. Goldens `preset-<id>-1080p`.
- Tests: `presets::tests` (old file keeps its look, partial and missing
  files, round trip of every preset and a custom look, Custom/Own labels,
  the Trinitron-style traits), `golden_presets`, `preset_thumbnails`.

GPU time (ms; `bars`, blending off for the older looks):

| Look | 1080p | 4K |
|---|---|---|
| Smooth (older) | 0.031 | 0.075 |
| CRT (older) | 0.137 | 0.424 |
| PAL TV (older) | 0.168 | 0.461 |
| `aperture-tv` | 0.156 | 0.458 |
| `family-rf` | 0.219 | 0.530 |

Within noise of D2 for the older looks.

### D4: mask v2 (done)

- `crt.mask_tvl` > 0 switches to the new mask (`mask_v2` in
  `shaders/crt_main.glsl`); 0 keeps the older fixed 3-pixel mask bit for
  bit. Period `p = max(2, round(picture height / mask_tvl))`, the same
  rule in Rust (`settings::mask_period`) for the menus.
- The per-period stripe rule, stated generally: each primary lights
  `n = round(p / 3)` neighbouring columns (at least 1), starting
  `s = max(1, floor(p / 3))` columns after the previous primary's start,
  wrapping round the period. It reproduces 11.7's list (2: magenta,
  green; 3: R, G, B; 4: R, G, B, black; 5: R, R+G, G+B, B, black; 6: R,
  R, G, G, B, B; 7: + black; 8: R, R, R+G, G, G+B, B, B, black). BGR
  mirrors the order; Mono lights `round(p / 2)` white columns.
- Integer arithmetic: a float `mod(x, 3.0)` returns 3 for some multiples
  of 3 on RADV (x times the rounded reciprocal), which dropped a primary
  (a test caught red missing entirely at p = 3). **Leftover:** the older
  mask has the same float `mod`, so some of its triads show blue where
  red belongs; it is kept unchanged so existing users' picture does not
  move.
- **Deviation from 11.7:** slot and shadow-mask rows follow the raster
  (one row per scanline, area-sampled over the pixel's height) instead of
  a vertical period `q` in output pixels. With `q` the slot rows beat
  against the scanlines: bands of 1.7 % on a flat field at 1440p (350
  TVL, curvature 0.5). Now 0.2 %, the same as the aperture grille. Slot
  gaps (a quarter of a line) fall between lines on even triads and
  across line centres on odd ones; shadow-mask dot rows shift by half a
  triad on odd lines, with half-dark gaps.
- `mask_policy = "preserve-brightness"`: the mask fades toward flat
  where its lit columns would clip (the mean of the mask stays 1, so
  brightness holds). `mask_layout` auto means RGB.
- Damper wires (aperture grille only): one at two thirds of the height,
  or two at a third and two thirds, `max(1, height / 1080)` pixels thick,
  35 % shadow, applied to the final (clipped) light so they show on white.
- Masks fade at the 2-pixel floor in small windows (as the older mask).
- Honest fallback: the menu shows the pitch actually drawn ("Drawn at
  about 360 TVL (3 pixels per triad at 1080 pixels high)") and a warning
  when the chosen pitch is finer than the picture can show ("... 800 TVL
  is drawn as 540. A larger window or a 4K display shows it."). The
  renderer publishes the picture height (`video::last_picture_height`).
- Tests: `mask_keeps_flat_field_brightness` (grille in RGB, BGR and
  Mono, slot and shadow; periods 2-8; worst 0.95 %, limit 2 %),
  `masks_make_no_moire` (each type with curvature 0.5 at 1080p, 1440p and
  4K; worst 0.32 %, limit 0.5 %), `settings::mask_periods_and_notes`,
  goldens `mask-{aperture-tv,family-rf,portable-rf}-{1080p,1440p,4k}` and
  `mask-mono-keep-brightness-1440p`.

### D5: beam and light (done)

- `beam_min`/`beam_max` replace the fixed 0.16/0.30 (the defaults).
- `even_scanlines`: the Gaussian integrated over each output pixel's
  height (an erf approximation, A&S 7.1.26), over the four nearest lines;
  the scanline fade-in moves from 1.5-2.5 to 0.75-1.25 rows per line.
  Off by default (the older beam); every preset turns it on, as it does
  the spread glow. `even_scanlines_at_any_scale`: on the new `lines`
  pattern (lines red, green, blue in turn, so each channel holds every
  third line) the light per line differs by 0.35 % at 1.62 rows per line,
  0.34 % at 1.89 and 0.21 % at 1080p, with scanlines still deep (darkest
  row 0.46, 0.38, 0.22 of the brightest). A CPU model of the older
  point-sampled beam gives 11 % and 4.5 % at the two small scales, which
  is why it fades its scanlines out there.
- P3 halation (`shaders/halo.frag`, images at half the framebuffer's
  size, `Pass::HaloH`/`HaloV`): `vis` reduced 2x with one bilinear fetch
  while blurring across, then down; sigma `halation_radius` Spectrum
  pixels, at most 13 taps. Runs with P1/P2 (new frames or changed
  settings), only when `halation` > 0. Cost: +0.015 ms at 1080p, +0.011 ms
  at 4K (limit 0.1 ms).
- `glow_mode = "spread"`: `mix(c, blurred vis, glow)` after the mask,
  which keeps the average light; "add" is the older glow.
- `raster_bloom`: the raster's scale `1 + raster_bloom x mean light` of
  the newest frame (CPU, every 7th pixel, only when on). The portable
  preset uses 0.015 (not in section 10's table; noted there).
- Fixed on the way: saturation above 1 pushed pure colours below 0 and
  `pow` made NaN, which spread as black bars through the PAL picture
  (the RF presets' D3 goldens had it); P1 now clamps.
- UI: a "Beam and light" group (even scanlines, beam widths, glow mode,
  halation and its reach, picture breathing) and the mask's pitch,
  stripe order, bright-colour policy and support wires.
- Goldens `light-crt-1080p`, `light-pal-1440p`; the preset goldens,
  thumbnails and mask goldens were rewritten (deliberately) for D4-D5.

GPU time (ms, `bars`):

| Look | 1080p | 4K |
|---|---|---|
| CRT (older) | 0.137 | 0.432 |
| CRT + halation 0.15 | 0.154 | 0.447 |
| CRT + even beam, spread glow, 400 TVL | 0.186 | 0.562 |
| `aperture-tv` | 0.229 | 0.699 |
| `family-rf` | 0.308 | 0.787 |

### D6: geometry and room (done)

- `curvature_shape`: spherical (the older warp) or cylindrical, which
  drops the warp's left-right bow of the sides: the sides stay straight,
  top and bottom bow (`cylindrical_tube_is_flat_top_to_bottom`: at
  curvature 1, 1080p, the sides bow 0 px cylindrical against 13 px
  spherical; the top bows 14 px in both).
- `corner_radius` replaces the fixed 0.03 (the default), corners only
  with curvature, as before. `overscan` (% per side) and raster bloom
  scale the raster inside the tube's face; the face's curved outline and
  corners are computed before them, so overscan does not hide the shape
  (with overscan applied first, the Trinitron-style preset's 5 % hid its
  curvature completely).
- Convergence: red and blue evaluated at their own offsets (Spectrum
  pixels): `convergence` sideways everywhere, `misconvergence` outwards
  with the square of the distance from the centre. Off costs nothing (the
  older CRT: 0.140 / 0.439 ms against 0.137 / 0.432 before D6, noise);
  on: +0.026 ms at 1080p, +0.10 ms at 4K with the older beam.
- `ambient` (moved to display space in the follow-up after D7):
  `col + ambient x (1 - col)` in linear light, the room's light
  on the glass. As first built, the table's values were linear, so 0.05
  lifted black to about 25 % grey in the output and the Trinitron-style
  TV's 0.02 to 17 %; the follow-up after D7 fixes this (black now shows
  `ambient` of white).
- `vignette` is an amount (D3) and is now measured on the face.
- UI: a "Shape and room" section (glass shape and rounded corners,
  enabled with curved glass; overscan; colour fringes and fringes at the
  edges; room light). "Beam and light" and "Shape and room" are
  collapsing sections so the menu stays short.
- Goldens `geom-cylindrical-1080p`, `geom-spherical-overscan-1080p`,
  `geom-convergence-ambient-1440p`; preset, mask goldens and thumbnails
  rewritten.
- **Leftover (performance):** the integrated beam evaluates 4 lines with
  2 erf each per channel, and convergence evaluates the raster 3 times.
  The presets with both cost 0.98 ms of tube time at 4K on the RX 9070 XT
  (0.26 at 1080p), well inside its budget; a reference iGPU at 4K may
  need a lookup texture for the integrated beam.

### D8: persistence (done)

- The trail lives in P2 (`history.frag`, `max(shown, trail x decay)`),
  per channel and in real time: decay `0.1^(dt / time)` where `time` is
  `persistence_ms` for green, x1.5 for red and x0.6 for blue (P22-like
  phosphors), and `dt` is measured from when the trail was last written
  for a new frame. With persistence on, P2 runs on every present (not
  only on new frames), so the trail fades between emulated frames on fast
  displays; the flicker detector still runs only when blending is on.
- `FrameMeta.time` (seconds) gives the present's time; the app leaves it
  `None` (the renderer's own clock); headless runs and goldens use
  emulated time (20 ms a frame). The per-present decay is excluded from
  the "settings changed" test, so P1 does not rerun every present.
- Persistence is the tube's: Sharp and Smooth ignore it.
- `persistence_decays_in_real_time`: on the `flash` pattern, the box's
  light after 8.5 ms against 0.5 ms is 0.1002 (green, limit 10 % +- 1
  point), red 0.214 and blue 0.0215 (as the factors give); a new frame
  and a repeated present at the same time agree; with persistence 0 the
  box is black at once. Golden `persistence-flash-crt-1080p`.
- UI: "Afterglow" and "Afterglow time (ms)" in Beam and light.
- At 50 Hz presents the presets' 5-8 ms afterglow is nearly invisible
  (0.3 % after 20 ms), as on a real tube; it shows on 100 Hz and faster
  displays, and fully with D9's BFI and rolling scan.

GPU time (ms, `bars`):

| Look | 1080p | 4K |
|---|---|---|
| CRT (older) | 0.140 | 0.439 |
| CRT + convergence 0.3 / 0.6 | 0.166 | 0.543 |
| CRT + persistence 0.3 | 0.141 | 0.419 |
| `aperture-tv` | 0.313 | 1.055 |
| `grille-monitor` | 0.314 | 1.053 |
| `portable-rf` | 0.389 | 1.090 |

### D7: PAL TV v2 (done, with leftovers)

The modelled PAL signal (`signal.subcarrier`, on in the three composite
and aerial presets). Code: `video/composite.rs` (clocks, parameters, the
decoder's kernel, a CPU reference), `shaders/composite.frag`,
`shaders/pal.glsl`, and the finishing step in `signal.frag`.

- **Passes.** P1a encodes the ULA's signal at 4 samples per Spectrum pixel:
  luma plus U and V on the subcarrier, `C = U sin(phi) + s V cos(phi)`
  with the PAL switch `s` per line. U and V are low-passed first, as an
  encoder does (sigma 0.71 px, about 1.3 MHz): without that, colours that
  alternate every pixel put a 0.9 MHz beat into the luma and flickered
  strongly. P1b decodes each line: a notch (one kernel: the signal minus
  its re-modulated colour, then the luma low-pass; the closed form is in
  `composite.rs`) or a comb with the line two above (luma `(c_n +
  c_n-2)/2`, colour `(c_n - c_n-2)/2`); colour demodulated with the
  regenerated carrier and low-passed (`pal.colour_bleed` sets the width as
  before, at least 0.85 px). The kernels (luma with notch or comb,
  low-pass and peaking in one weight; colour; the carrier's advance per
  tap) are computed on the CPU into a 129-entry table in the UBO, so the
  loop has no transcendental functions. The finishing step in
  `signal.frag` takes the decoded samples (Catmull-Rom to the tube's 8 per
  pixel), averages the colour with the line above (PAL-D; off: PAL-S),
  applies the hum bar and the TV's controls.
- **Clocks** (section 3.2). 16K, 48K, TC2048 and Pentagon: 0.63337
  cycles per pixel, 0.7516 per line, `crawl_step` (0.48) per frame, so
  the pattern inverts every frame and drifts 0.02 cycles a frame. 128K,
  +2, +2A, +3: 5/8 cycle per pixel, whole cycles per line and frame: the
  pattern stands still. The comb needs the broadcast quarter-line offset;
  on the locked 128K lines it would cancel the colour, so it falls back to
  the notch (as comb-filter TVs did with non-standard signals).
- **The 25 Hz colour flicker.** The 48K's pattern inverts every frame.
  The eye cannot follow colour at 25 Hz and sees the mean, so with flicker
  blending on (every preset) P2 averages the colour (not the brightness)
  of the last two decoded frames where nothing alternates in the raw
  frames; the slow crawl and the 25 Hz brightness shimmer stay. With
  blending off the frames are shown as decoded.
- **Faults**, only on the models that had them: jail bars (a faint 8-pixel
  luma pattern: 16K and 48K composite and aerial, 128K and grey +2 RGB);
  Issue 1-2 colour bias (16K and 48K: a carrier leak at a fixed phase,
  a yellow tint with the delay line, Hanover bars without).
- **Aerial** (`pal.rf` > 0): a ghost (a delayed copy of the whole signal,
  so its colour shifts with the carrier's phase), snow (white noise at two
  knots per pixel, interpolated: streaks along the line, and colour snow
  where it falls in the colour band), a hum bar rolling at the frame
  rate's difference from 50 Hz (12.5 s on the 48K, 50 s on the 128K).
  `noise`, `ghost`, `ghost_px` and `hum` are new settings; all three
  amounts 0 means "follow `rf`" (0.5, 0.24 and 0.16 times it, the
  portable preset's values at 0.5), and the "Aerial interference" slider
  resets them to that, so it stays the one control (section 10.3).
- **Levels and TV controls** on every tube path: `normal_level` moves the
  palette's non-bright 0xD7 (two straight segments, so ULAplus colours
  follow); brightness, contrast, colour, `crt_gamma` (D3); `luma_mhz`
  (sigma = 0.1325 x 7 / MHz; 0 keeps the older 0.38 px plus the aerial's
  softening) and `sharpness` (peaking) on the PAL paths.
- The older PAL model (carrier off) also takes `luma_mhz`, `delay_line`,
  `normal_level`, jail bars and the colour bias; at their defaults it is
  unchanged (`golden_filters` passes).
- **UI:** a "Signal and TV controls" section: colour carrier, decoder,
  sharpness (need the carrier; a note says so), delay line, colour bias,
  picture detail, jail bars, then the TV's controls. Disabled controls
  say what they need.
- **Tests:** `cpu_reference_matches_the_shader` (the f64 reference in
  `composite.rs`, written directly from the formulas, against the GPU
  through a tube that passes the signal unchanged, 2816 x 2368, 8 lines of
  `bars` per case: 48K notch with every fault, ghost and hum, largest
  difference 0.89/255; 48K comb, PAL-S, levels 0.87/255; 128K aerial with
  snow 0.94/255); `the_128k_pattern_stands_still_and_the_48k_crawls`
  (128K frames 2 and 3 identical; 48K frames 2 and 3 differ by 29/255,
  frames 2 and 52 identical; at `crawl_step` 0.25 frames 2 and 6
  identical, 2 and 4 differ; the colour flicker between frames 36 -> 5.3
  with blending); `dither_shows_cross_colour_only_on_composite` (mean
  colourfulness of a white and black one-pixel checkerboard: 0.53
  composite, 0.000 RGB, 0.000 the older PAL model, 0.000 on a plain
  field); unit tests for the clocks, the faults per model, the aerial
  macro and the crawl phases. Goldens `pal2-48k-dither-1080p`,
  `pal2-128k-bars-1080p`, `pal2-48k-comb-aerial-1080p`; the composite
  presets', `aperture-tv`'s (its `normal_level` 0.80 now applies) and
  `rgb-scart-tv`'s goldens and thumbnails rewritten.

GPU time (ms, `bars`, signal passes in brackets):

| Look | 1080p | 4K |
|---|---|---|
| PAL, carrier off (older model) | 0.174 (0.072) | 0.488 (0.090) |
| PAL, carrier on | 0.207 (0.102) | 0.516 (0.117) |
| `portable-rf` before D7 | 0.389 (0.148) | 1.090 (0.163) |
| `portable-rf` | 0.457 (0.210) | 1.169 (0.231) |
| `family-rf` | 0.460 (0.208) | 1.184 (0.226) |
| `composite-monitor` | 0.432 (0.181) | 1.155 (0.197) |

The first version computed the kernels per tap (exp, sin, cos): the
carrier cost 0.140 ms of signal time; the table brought it to 0.102.

**Leftovers.**
- 128K audio crosstalk (`audio_crosstalk`): the renderer has no per-line
  audio level from the core; the setting is kept (presets set it) but has
  no effect and no control yet.
- The RGB path ignores `luma_mhz`: the tube draws the sharp edge between
  texels; a signal-rate RGB low-pass needs the RGB path oversampled.
- `signal.path` is not a separate setting: `filter` and `pal.rf` decide
  it, as section 11.12 says older files do, so the two cannot disagree.
- Whether the TEA2000 flips the PAL switch every frame over 311 lines is
  unverified (section 3.2); the switch follows the line number.
- Flicker blending's detector looks one line up (the delay line); the
  comb also reads two and three lines up, so a GigaScreen edge can leave
  a line of 25 Hz flicker under it.

### Follow-up after D7: room light and blue on black (done)

- **Room light in display space.** In linear light, the §10 values lifted
  black to about 25 % grey (0.05 linear is 0.26 after the output gamma):
  Glimmerwood's black paper read as grey, and a Trinitron's deep black was
  gone. `ambient` is now added after the tube's output gamma, `col +
  ambient x (1 - col)`, inside the face: a black screen shows `ambient`
  of white. The presets are retuned (table in 10.2): `portable-rf` 0.035,
  `family-rf` 0.03 (the aerial's snow adds a little), `composite-monitor`
  0.025, `rgb-scart-tv` 0.035, `aperture-tv` and `grille-monitor` 0.012,
  `pro-monitor`, `clean` and `upscaler` 0. `aperture-tv`'s brightness
  control goes from 0.03 to 0.01 (it lifted black by 2 % on its own); its
  contrast 1.08 keeps it punchier than the family TV. The "Room light"
  slider keeps its 0-0.15 range for more glare.
- `room_light_sets_the_black_level` renders a black screen with every
  preset: `portable-rf` 3.8 % of white (9.8/255), `family-rf` 3.2 %,
  `composite-monitor` 2.4 %, `rgb-scart-tv` 3.5 %, `aperture-tv` 1.8 %
  (4.7/255), `grille-monitor` 1.2 %, `pro-monitor`, `clean` and
  `upscaler` 0 (limits 4.2 %, 2.1 %, 0).
- **Blue on black through RF and composite.** The `ink` test pattern
  (blue squares and strokes 1 and 2 pixels wide on black) and
  `blue_ink_keeps_its_pal_luma`: through the modelled composite signal
  with `family-rf`'s settings, a large normal-blue area decodes to
  (0.000, 0.000, 0.839), luma 0.0957 against the PAL Y of Spectrum blue
  at level 0.84, 0.114 x 0.84 = 0.0958 (0.0930 through the aerial, with
  its ghost and snow). Strokes 2 pixels wide keep all of that luma, 1-pixel
  ones about 95 %; their colour, a 1.3 MHz signal, spreads over about 3
  pixels and dims, as on a real TV. The model is right, so nothing was
  brightened; the illegibility came from the grey room light, which took
  most of the contrast. Through the whole `family-rf` tube a blue square
  shows (0.05, 0.05, 0.86), luma 0.14 (room light, glow and halation on
  top of the signal's 0.094).
- Goldens rewritten with `FERRITE_UPDATE_GOLDENS=1` for the preset, mask
  and geometry groups (only those with room light changed: the presets
  with it, `mask-aperture-tv-*`, `mask-family-rf-*`, `mask-portable-rf-*`
  and `geom-convergence-ambient-1440p`, where 0.08 is now a deliberately
  strong glare); thumbnails in `assets/looks/` rewritten. `golden_filters` passes (room light
  is 0 unless a preset or the user sets it).
- Shots: `tmp/u4-presets/{glimmerwood,bars}-<preset>-1080p.png`, and
  `ink-{family-rf,portable-rf,composite-monitor}-1080p.png`.
- GPU (bars, 1080p / 4K): `family-rf` 0.460 / 1.184 ms before, 0.441 /
  1.135 after; `aperture-tv` 0.319 / 0.862 after (the change is a reorder,
  within noise). `compare_refs.py` 41 PASS + 1 INFO; video tests 35 pass
  twice.

### D9: motion v1 (done; needs a real monitor)

- **Code:** `src/video/motion.rs` (frame mapping, BFI with the
  anti-retention swap, the rolling-scan CPU reference, the disable rules,
  the missed-vblank counter, the Statistics line), `motion_out()` in
  `shaders/common.glsl` (every present shader calls it through
  `encode_output`; `pc.motion`, a sixth push-constant vec4, is zero in
  every other pass and when off, so nothing else changes), the app's
  per-present call in `app.rs` (`Motion::frame` with display sync's
  vblank count), `[video.motion] mode = "off" | "bfi" | "rolling"`, `gain`
  (0.5-0.8, default 0.7), `warned`.
- **Frame mapping** (11.8.1): display sync already runs one emulated
  frame every `k` vblanks; the refresh is `vblank mod k`, 0 at the blank
  the new frame arrives.
- **BFI** (11.8.2): one lit refresh, `k - 1` black; on even ratios the
  lit refresh moves by one every 60 s. The gain is the rolling scan's
  only (an SDR lit refresh cannot be brighter).
- **Rolling scan** (11.8.3) in SDR (`H = 1`), per channel in linear
  light, on the present's output colour: emission `g x L x k` refreshes
  from `y x k`, plus the previous frame's tail. The present pass has no
  previous tube image, so the tail uses the current picture (exact for
  still pictures; for moving ones the rows above the beam show the new
  frame's colour in the tail: a small error, no tearing). The cached-tube
  and scissor options of 11.8.3 are D10.
- **Disable rules:** off unless chosen and its flicker warning accepted;
  off without display sync (refresh 50 x k Hz within 2 %, FIFO, window
  visible), at 50 Hz (`k = 1`), with VRR (D10 has no detection yet, so
  this is the rule only) and while paused or stopped in the debugger
  (the last present is then the full picture). Statistics and the
  settings say why.
- **Missed vblanks:** counted from present times on the CPU (an interval
  over 1.5 periods, unless the next comes within 0.75: jitter);
  `VK_KHR_present_wait` is not used yet (D10). Shown in the Statistics
  overlay's `motion` line.
- **Flicker warning:** the first time a mode is chosen, in the settings
  (`u41-motion-warning.png`); nothing changes until "I understand".
- **Per-vblank presents** reuse the last UI meshes: while motion is on,
  a present that is not the first of its frame skips the UI pass
  (`App::ui_pass`) and draws the previous pass's meshes, unless a window
  event came in, egui animates, or a capture is pending
  (`Motion::reuse_ui`). With motion off the app builds the UI every
  present, as before.
- **Tests** (`video::motion::tests`, 8): `rolling_scan_energy_per_row`
  (the CRT.md criterion: per row, the light summed over the frame's `k`
  refreshes is `gain x L x k` within 1e-5, for k 2-4, gains 0.5-0.8, 51
  heights, 21 levels; no refresh over full intensity), `frame_mapping`,
  `bfi_cadence_and_anti_retention`, `disable_rules`,
  `missed_vblanks_fake_clock` (200 Hz with +-0.3-period jitter: 0 missed
  in 2000; a gap of 2 blanks: 2; a pause is not a miss),
  `gpu_follows_the_reference` (off screen on the GPU: BFI's lit refresh
  byte-identical to no motion, its dark refresh black; each row of each
  rolling-scan refresh within 2/255 of the CPU reference, and the rows'
  light summed = gain x L within 0.03), `ui_reuse_between_frames` (at
  200 Hz only blanks 4n build the UI; never with motion off, paused, an
  event pending or nothing cached), `gpu_cost` (measures only with
  `FERRITE_U41_COST` set). Video goldens unchanged.
- **Shots:** `docs/studio/ux/u41/u41-bfi-100hz.png` and
  `u41-rolling-200hz.png` (the refreshes of one frame, GPU read-backs),
  `u41-motion-warning.png`, `u41-motion-off-rule.png`.
- **GPU cost** (`FERRITE_U41_COST=1 cargo test --bins gpu_cost --
  --nocapture`: the present pass's timer, CRT filter, bars, 240 presents
  off screen with the motion parameters forced, as display sync is not
  possible headless): 1080p off 0.112, BFI 0.116, rolling scan 0.131 ms;
  4K off 0.417, BFI 0.417, rolling scan 0.488 ms. BFI's dark refresh still
  runs the tube (the shader blacks the result), so the tube's state stays
  warm for the lit one.
- **Left for D9:** `VK_KHR_present_wait` for the missed-vblank counter
  (the CPU present-interval counter is used everywhere); the windowed
  present path (UI reuse, the per-present motion parameters) is compiled
  and its logic unit-tested, but it cannot run headless here.
- **Needs the user's monitor:** at 100/150/200 Hz with vsync FIFO (a
  120/144 Hz display does not lock: D10), turn each mode on and check the
  motion, the brightness, no tearing, and the Statistics `motion` line's
  missed-vblank count over 10 minutes at 1080p/200 Hz (the D9 criterion).

### D12: bezel (done)

- **Code:** `src/video/bezel.rs`, `shaders/bezel.frag`, a blended
  pipeline in `display.rs`, the draw after the picture in `mod.rs`
  (inside the tube's GPU timer); `letterbox_in` puts the picture inside
  the opening, so every screen <-> picture mapping follows. `[video.bezel]
  style = "none" | "portable" | "tv" | "monitor"` (none by default),
  `reflection` (0.5), `glare` (0.3), `ambient_light` (0.3). Shown in play
  mode and full screen only. UI: Picture settings > Bezel.
- **Design** (11.10): rounded-rectangle SDFs for the opening and the
  cabinet, an inward bevel lit from above, matte plastic with grain, the
  picture mirrored across the nearest edge on the bevel and blurred with
  the distance (5 taps of the picture texture instead of a mip chain),
  glare on the glass (upper left, additive), the picture's average colour
  (3x3 taps) as ambient tint. Not done: temporal smoothing of the ambient
  tint.
- **Tests** (`video::bezel::tests`, 3): off by default, in the studio and
  in old files, on in play mode and full screen; the opening's margins;
  on the GPU the cabinet colour at the side, black in its rounded corner,
  and the picture itself unchanged (no glare).
- **Cost** (`display_gpu_ms_avg`, CRT filter, Glimmerwood's title, play
  mode, 2700 frames): 1080p none 0.135, portable 0.138, TV 0.148, monitor
  0.151 ms; 4K none 0.319, portable 0.313, TV 0.315, monitor 0.332 ms. At
  most +0.02 ms here, within 11.11's budget.
- **Shots:** `u41-bezel-{none,portable,tv,monitor}.png` (1080p, play
  mode), `u41-bezel-portable-bars.png` (the reflection on a coloured
  border, reflection 1, glare 0.6).

### D14: the user's display guide (done)

`docs/studio/DISPLAY-GUIDE.md`: the presets, the controls by group,
monitor advice (50/100/200 Hz modes, vsync and display sync, VRR, HDR,
resolution and masks, OLED and BGR panels), flicker safety. Checked
against the labels in `src/ui/display.rs` and the Video menu.

### D10, D11, D13: not started

D10 (fractional display sync, present timing, VRR detection and pacing,
the judder blend, the cached tube), D11 (HDR) and D13 (web parity) are
left. D13 can now use headless Chrome (`/usr/bin/google-chrome-beta
--headless=new --no-sandbox` inside `unshare -n`; the driver
`ports/web/tests/chrome.mjs` from U4.1's D15) for its web goldens.

