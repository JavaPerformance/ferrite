// The picture: WebGL2 with the desktop application's display filters
// (crates/ferrite/shaders: sharp, smooth, CRT, PAL TV) ported to GLSL ES
// 3.00, or canvas 2D (nearest neighbour) where WebGL2 is unavailable.
//
// The framebuffer is uploaded straight from the wasm memory: 32-bit pixels
// 0xFFRRGGBB, i.e. bytes B, G, R, A, uploaded as RGBA and swizzled back
// (.bgr) in the shaders.

export const FB_W = 352;
export const FB_H = 296;
const PAPER_X = 48;
const PAPER_Y = 48;

/** Visible source rectangle [x, y, w, h] in 352-wide picture units. */
export function borderCrop(border) {
  switch (border) {
    case 'normal': return [PAPER_X - 32, PAPER_Y - 32, 256 + 64, 192 + 64];
    case 'small': return [PAPER_X - 16, PAPER_Y - 16, 256 + 32, 192 + 32];
    case 'none': return [PAPER_X, PAPER_Y, 256, 192];
    default: return [0, 0, FB_W, FB_H];
  }
}

/** Pixel aspect ratio of a Spectrum on a PAL television (see the desktop's video/mod.rs). */
export function palPixelAspect(cpuHz) {
  return 14750000 / (2 * cpuHz) / 2;
}

/** Letterboxed destination rectangle [x, y, w, h] (desktop `letterbox`). */
export function letterbox(outW, outH, srcW, srcH, par, integer) {
  const dispW = srcW * par;
  const dispH = srcH;
  const fit = Math.min(outW / dispW, outH / dispH);
  let w;
  let h;
  if (integer && fit >= 1) {
    const n = Math.max(1, Math.floor(Math.min(outH / dispH, outW / dispW)));
    w = Math.abs(par - 1) < 1e-6 ? n * srcW : Math.round(n * dispW);
    w = Math.min(w, outW);
    h = n * dispH;
  } else {
    w = Math.round(dispW * fit);
    h = Math.round(dispH * fit);
  }
  w = Math.max(1, w);
  h = Math.max(1, h);
  return [Math.floor((outW - Math.min(w, outW)) / 2), Math.floor((outH - Math.min(h, outH)) / 2), w, h];
}

const VERT = `#version 300 es
out vec2 v_uv;
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  v_uv = p;
  gl_Position = vec4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
}`;

const COMMON = `#version 300 es
precision highp float;
precision highp int;
uniform sampler2D u_tex;
uniform vec4 u_src;    // xy: crop origin, zw: crop size (texels)
uniform vec4 u_sizes;  // xy: texture size (texels), zw: viewport size (pixels)
uniform vec4 u_origin; // xy: viewport origin (pixels), w: frame counter
uniform vec4 u_crt;    // x: scanlines, y: mask strength, z: glow, w: curvature
uniform vec4 u_crt2;   // x: vignette, y: mask type, z: PAL colour bleed, w: PAL RF
in vec2 v_uv;
out vec4 o_color;
vec3 tex_rgb(vec2 t) { return texture(u_tex, t).bgr; }
vec3 fetch_rgb(ivec2 p) { return texelFetch(u_tex, p, 0).bgr; }
vec2 texel_pos(vec2 uv) { return u_src.xy + uv * u_src.zw; }
`;

const SHARP = COMMON + `
void main() {
  vec2 t = (floor(texel_pos(v_uv)) + 0.5) / u_sizes.xy;
  o_color = vec4(tex_rgb(t), 1.0);
}`;

// Sharp bilinear: nearest inside each texel, a one-pixel blend at the edges.
const SMOOTH = COMMON + `
void main() {
  vec2 texel = texel_pos(v_uv);
  vec2 scale = max(u_sizes.zw / u_src.zw, vec2(1.0));
  vec2 base = floor(texel);
  vec2 d = fract(texel) - 0.5;
  vec2 region = 0.5 - 0.5 / scale;
  vec2 f = (d - clamp(d, -region, region)) * scale + 0.5;
  o_color = vec4(tex_rgb((base + f) / u_sizes.xy), 1.0);
}`;

const CRT_MAIN = `
const float IN_GAMMA = 2.4;
const float OUT_GAMMA = 2.2;
float hscale() { return u_sizes.x / 352.0; }
vec3 beam(float d, vec3 c) {
  vec3 sigma = mix(vec3(0.16), vec3(0.30), sqrt(c));
  vec3 x = d / sigma;
  return exp(-0.5 * x * x) / (sigma * 2.5066283);
}
vec3 phosphor_mask(vec2 px, float dark, int type, out float average) {
  vec3 m = vec3(1.0);
  average = 1.0;
  if (type == 1 || type == 2) {
    float p = mod(floor(px.x), 3.0);
    m = p < 1.0 ? vec3(1.0, dark, dark) : p < 2.0 ? vec3(dark, 1.0, dark) : vec3(dark, dark, 1.0);
    average = (1.0 + 2.0 * dark) / 3.0;
    if (type == 2) {
      float column = floor(px.x / 3.0);
      float row = mod(floor(px.y) + mod(column, 2.0) * 2.0, 4.0);
      if (row < 1.0) m *= dark;
      average *= (3.0 + dark) / 4.0;
    }
  } else if (type == 3) {
    float x = fract((floor(px.x) + floor(px.y) * 3.0) / 6.0);
    m = vec3(dark);
    if (x < 0.333) m.r = 1.0; else if (x < 0.666) m.g = 1.0; else m.b = 1.0;
    average = (1.0 + 2.0 * dark) / 3.0;
  }
  return m;
}
vec2 warp(vec2 uv, float k) {
  vec2 c = uv * 2.0 - 1.0;
  c *= vec2(1.0 + c.y * c.y * (k / 32.0), 1.0 + c.x * c.x * (k / 24.0));
  return c * 0.5 + 0.5;
}
void main() {
  vec2 uv = v_uv;
  float curvature = u_crt.w;
  float edge = 1.0;
  if (curvature > 0.0) {
    uv = warp(uv, curvature);
    vec2 d = min(uv, 1.0 - uv) * u_sizes.zw;
    float r = 0.03 * min(u_sizes.z, u_sizes.w);
    vec2 q = max(vec2(r) - d, 0.0);
    edge = clamp(r - length(q) + 0.5, 0.0, 1.0);
    if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) edge = 0.0;
  }
  vec2 texel = texel_pos(uv);
  float lines_px = u_sizes.w / u_src.w;
  float scan = u_crt.x * smoothstep(1.5, 2.5, lines_px);
  float mask_strength = u_crt.y * smoothstep(2.0, 3.0, u_sizes.z / u_src.z);
  float y = texel.y - 0.5;
  float row0 = floor(y);
  float dy = y - row0;
  vec3 c0 = line_color(texel.x, int(row0));
  vec3 c1 = line_color(texel.x, int(row0) + 1);
  vec3 lines = c0 * beam(dy, c0) + c1 * beam(1.0 - dy, c1);
  vec3 flat_ = mix(c0, c1, smoothstep(0.35, 0.65, dy));
  vec3 col = mix(flat_, lines, scan);
  float avg;
  vec3 m = phosphor_mask(gl_FragCoord.xy - u_origin.xy, 1.0 - mask_strength, int(u_crt2.y), avg);
  col *= m / avg;
  float glow = u_crt.z;
  if (glow > 0.0) {
    vec2 inv = 1.0 / u_sizes.xy;
    vec3 g = vec3(0.0);
    for (int j = -1; j <= 1; j++) {
      for (int i = -1; i <= 1; i++) {
        float w = (i == 0 ? 2.0 : 1.0) * (j == 0 ? 2.0 : 1.0);
        vec3 s = tex_rgb((texel + vec2(float(i) * hscale(), float(j)) * 1.75) * inv);
        g += w * pow(s, vec3(IN_GAMMA));
      }
    }
    col += glow * g / 16.0;
  }
  float vignette = u_crt2.x;
  if (vignette > 0.0) {
    float v = 16.0 * uv.x * uv.y * (1.0 - uv.x) * (1.0 - uv.y);
    col *= mix(1.0, pow(clamp(v, 0.0, 1.0), 0.3), vignette);
  }
  col = pow(clamp(col, 0.0, 1.0), vec3(1.0 / OUT_GAMMA)) * edge;
  o_color = vec4(col, 1.0);
}`;

const CRT = COMMON + `
vec3 fetch_lin(ivec2 p) {
  p = clamp(p, ivec2(0), ivec2(u_sizes.xy) - 1);
  return pow(fetch_rgb(p), vec3(2.4));
}
vec3 line_color(float x, int row) {
  float xs = x - 0.5;
  float x0 = floor(xs);
  float f = smoothstep(0.3, 0.7, xs - x0);
  return mix(fetch_lin(ivec2(int(x0), row)), fetch_lin(ivec2(int(x0) + 1, row)), f);
}
` + CRT_MAIN;

const PAL = COMMON + `
vec3 rgb2yuv(vec3 c) {
  float y = dot(c, vec3(0.299, 0.587, 0.114));
  return vec3(y, 0.492 * (c.b - y), 0.877 * (c.r - y));
}
vec3 yuv2rgb(vec3 c) {
  return vec3(c.x + 1.140 * c.z, c.x - 0.395 * c.y - 0.581 * c.z, c.x + 2.032 * c.y);
}
vec3 fetch_yuv(int x, int row) {
  ivec2 p = clamp(ivec2(x, row), ivec2(0), ivec2(u_sizes.xy) - 1);
  return rgb2yuv(fetch_rgb(p));
}
float hash(vec2 p) {
  p = fract(p * vec2(443.897, 441.423));
  p += dot(p, p.yx + 19.19);
  return fract((p.x + p.y) * p.x);
}
vec3 line_color(float x, int row) {
  float hs = u_sizes.x / 352.0;
  float bleed = u_crt2.z;
  float rf = u_crt2.w;
  float sl = (0.38 + 0.25 * rf) * hs;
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
    uv += 0.5 * (a.yz + b.yz) * wcc;
    wc += wcc;
  }
  y /= wy;
  uv /= wc;
  if (rf > 0.0) {
    y += 0.10 * rf * fetch_yuv(int(floor(x0 - 5.0 * hs)), row).x;
    y += (hash(vec2(x * 0.37, float(row)) + u_origin.w * 0.013) - 0.5) * 0.10 * rf;
    y /= 1.0 + 0.05 * rf;
  }
  vec3 rgb = clamp(yuv2rgb(vec3(y, uv)), 0.0, 1.0);
  return pow(rgb, vec3(2.4));
}
` + CRT_MAIN;

const FILTERS = { sharp: SHARP, smooth: SMOOTH, crt: CRT, pal: PAL };
const MASKS = { none: 0, grille: 1, slot: 2, shadow: 3 };

export class Video {
  constructor(canvas) {
    this.canvas = canvas;
    this.gl = null;
    this.ctx2d = null;
    this.programs = {};
    this.tex = null;
    this.texW = 0;
    this.texH = 0;
    this.frameCounter = 0;
    this.lost = false;
    this.opts = {
      filter: 'smooth', border: 'full', aspect: 'pal', integer: false,
      scanlines: 0.75, mask: 'grille', maskStrength: 0.3, glow: 0.1, curvature: false, vignette: false,
      bleed: 1.0, rf: 0.0,
    };
    this.cpuHz = 3500000;
    this.valignTop = false;
    this.init();
    canvas.addEventListener('webglcontextlost', (e) => {
      e.preventDefault();
      this.lost = true;
    });
    canvas.addEventListener('webglcontextrestored', () => {
      this.lost = false;
      this.programs = {};
      this.tex = null;
      this.initGl(this.gl);
    });
  }

  get kind() {
    return this.gl ? 'WebGL2' : 'Canvas 2D';
  }

  init() {
    let gl = null;
    try {
      gl = this.canvas.getContext('webgl2', {
        alpha: false, antialias: false, depth: false, stencil: false, preserveDrawingBuffer: false,
        powerPreference: 'default',
      });
    } catch {
      gl = null;
    }
    if (gl && this.initGl(gl)) {
      this.gl = gl;
      return;
    }
    this.gl = null;
    this.ctx2d = this.canvas.getContext('2d', { alpha: false });
    this.off = document.createElement('canvas');
  }

  initGl(gl) {
    const vs = this.compile(gl, gl.VERTEX_SHADER, VERT);
    if (!vs) return false;
    this.vs = vs;
    this.vao = gl.createVertexArray();
    // Compile the default filter now; the others on first use.
    if (!this.program(gl, 'smooth') || !this.program(gl, 'sharp')) return false;
    this.tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);
    this.texW = 0;
    this.texH = 0;
    return true;
  }

  compile(gl, type, src) {
    const s = gl.createShader(type);
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) {
      console.warn('shader:', gl.getShaderInfoLog(s));
      return null;
    }
    return s;
  }

  program(gl, name) {
    if (this.programs[name] !== undefined) return this.programs[name];
    const fs = this.compile(gl, gl.FRAGMENT_SHADER, FILTERS[name]);
    let p = null;
    if (fs) {
      p = gl.createProgram();
      gl.attachShader(p, this.vs);
      gl.attachShader(p, fs);
      gl.linkProgram(p);
      if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) {
        console.warn('program:', gl.getProgramInfoLog(p));
        p = null;
      }
    }
    const entry = p && {
      p,
      u: Object.fromEntries(['u_tex', 'u_src', 'u_sizes', 'u_origin', 'u_crt', 'u_crt2'].map((n) => [n, gl.getUniformLocation(p, n)])),
    };
    this.programs[name] = entry;
    return entry;
  }

  /** Resize the backing store to the element size in device pixels. */
  resize(cssW, cssH, dpr) {
    const w = Math.max(1, Math.round(cssW * dpr));
    const h = Math.max(1, Math.round(cssH * dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
      return true;
    }
    return false;
  }

  pixelAspect() {
    return this.opts.aspect === 'square' ? 1 : palPixelAspect(this.cpuHz);
  }

  /** Draw the frame. `fb` is a Uint8Array view of width*height*4 bytes (BGRA). */
  draw(fb, width, height, rgbaFn) {
    if (this.lost) return;
    const outW = this.canvas.width;
    const outH = this.canvas.height;
    const [cx, cy, cw, ch] = borderCrop(this.opts.border);
    const [vx, cy0, vw, vh] = letterbox(outW, outH, cw, ch, this.pixelAspect(), this.opts.integer);
    // Tall stage (phone in portrait): picture at the top, controls below.
    const vy = this.valignTop ? 0 : cy0;
    const k = width / FB_W; // 2 on the Timex's 704-wide framebuffer
    this.rect = [vx, vy, vw, vh];
    if (this.gl) {
      const gl = this.gl;
      const o = this.opts;
      const prog = this.program(gl, o.filter) || this.program(gl, 'smooth');
      gl.bindTexture(gl.TEXTURE_2D, this.tex);
      if (this.texW !== width || this.texH !== height) {
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, fb);
        this.texW = width;
        this.texH = height;
      } else {
        gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, fb);
      }
      gl.viewport(0, 0, outW, outH);
      gl.clearColor(0, 0, 0, 1);
      gl.clear(gl.COLOR_BUFFER_BIT);
      const glY = outH - vy - vh;
      gl.viewport(vx, glY, vw, vh);
      gl.useProgram(prog.p);
      gl.bindVertexArray(this.vao);
      gl.activeTexture(gl.TEXTURE0);
      gl.uniform1i(prog.u.u_tex, 0);
      gl.uniform4f(prog.u.u_src, cx * k, cy, cw * k, ch);
      gl.uniform4f(prog.u.u_sizes, width, height, vw, vh);
      this.frameCounter = (this.frameCounter + 1) % 4096;
      gl.uniform4f(prog.u.u_origin, vx, glY, 0, this.frameCounter);
      gl.uniform4f(prog.u.u_crt, o.scanlines, o.maskStrength, o.glow, o.curvature ? 1 : 0);
      gl.uniform4f(prog.u.u_crt2, o.vignette ? 0.6 : 0, MASKS[o.mask] ?? 1, o.bleed, o.rf);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    } else {
      const c = this.ctx2d;
      const rgba = rgbaFn();
      if (this.off.width !== width || this.off.height !== height) {
        this.off.width = width;
        this.off.height = height;
        this.offCtx = this.off.getContext('2d');
        this.img = this.offCtx.createImageData(width, height);
      }
      this.img.data.set(rgba);
      this.offCtx.putImageData(this.img, 0, 0);
      c.fillStyle = '#000';
      c.fillRect(0, 0, outW, outH);
      c.imageSmoothingEnabled = false;
      c.drawImage(this.off, cx * k, cy, cw * k, ch, vx, vy, vw, vh);
    }
  }
}
