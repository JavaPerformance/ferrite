# zx-gfx

The graphics layer of Ferrite's game studio: Spectrum screens and their
file formats, image-to-Spectrum conversion with attribute optimisation,
sprites, tiles, fonts, and export as Ferrite assembler source or raw bytes.
It is pure data plus algorithms with no UI. The editors render the
`Image`s this crate returns.

`#![forbid(unsafe_code)]`. The only dependency is `png`, used for PNG
import and export. `z80-asm` and `zx` are dev-dependencies, used to check
the output against the real assembler and the emulator.

```rust
use zx_gfx::{convert, ConvertOptions, Dither, Fit, Image, Prepared};

let img = Image::decode_png(&std::fs::read("photo.png")?)?;
let opts = ConvertOptions { fit: Fit::Cover, dither: Dither::FloydSteinberg, ..Default::default() };
let c = convert(&img, &opts);
std::fs::write("photo.scr", c.result.to_scr())?;         // 6912 bytes
println!("ΔE {:.1}, {:?}", c.error.perceived, c.timings.total());

// Interactive preview: resample once, re-quantise on every slider change.
let prepared = Prepared::screen(&img, &opts);
let preview = prepared.to_screen(&ConvertOptions { dither: Dither::Bayer4, ..opts.clone() });
let rgba = preview.result.render(false);                  // 256x192 RGBA
```

## API

### Images

`Image { width, height, data }` is RGBA8, row-major and not premultiplied,
which is what egui's `ColorImage::from_rgba_unmultiplied` takes. It has
`decode_png` (any PNG colour type or bit depth), `encode_png`,
`from_argb`/`to_argb` (the `zx` framebuffer's `0xAARRGGBB`), `get`, `set`,
`blend`, `crop`, `blit`, `scaled` and `fill_rect`.

### Screens (`screen.rs`, `palette.rs`)

| Item | What |
|---|---|
| `line_offset(y)`, `pixel_offset(x, y)`, `pixel_address(x, y)`, `offset_to_xy(o)`, `attr_offset`, `attr_address` | The interleaved layout: address = `010 Y7 Y6 Y2 Y1 Y0 \| Y5 Y4 Y3 X7..X3`. |
| `Attr(u8)` | Ink bits 0-2, paper 3-5, BRIGHT 6, FLASH 7. `colours(flash_phase)` gives palette indices; `ulaplus_entries()` gives (CLUT*16+ink, CLUT*16+8+paper). |
| `Screen { bitmap: [u8; 6144], attrs: [u8; 768] }` | Memory layout at 0x4000. `pixel`/`set_pixel`, `byte`/`set_byte`, `attr`/`set_attr`, `put_glyph`, `from_linear`/`to_linear` (192 lines of 32 bytes, top to bottom), `from_scr`/`to_scr` (6912 bytes), `render(flash_phase)` to RGBA, `render_argb`. |
| `HiColourScreen { bitmap, attrs: [u8; 6144] }` | Timex SCLD mode 2: one attribute per 8x1 pixels at 0x6000, in the bitmap's interleaved order. The file is 12288 bytes (bitmap then attributes; a 13th mode byte is accepted on load). |
| `UlaPlusScreen { screen, palette: [u8; 64] }` | The attribute's bits 7-6 select one of 4 CLUTs. The palette holds GRB332 values. The file is 6976 bytes (`.scr` + 64 palette bytes). |
| `Bitmap { width, height, cell_height, bits, attrs }` | 1 bpp of any size with 8x8 or 8x1 attribute cells. This is the converter's output before it is packed into a screen, sprite or tile set. |
| `palette::PALETTE` | 16 entries (colour + 8 * bright). Normal colours are 0xD7 and bright ones 0xFF; entries 0 and 8 are both black. These are exactly the values the `zx` crate draws. |
| `palette::ulaplus_rgb` / `ulaplus_nearest` / `ulaplus_default_palette` | GRB332 expanded the same way the `zx` crate expands it: `v<<5 \| v<<2 \| v>>1`, and blue's 2 bits become 3. |

### Conversion (`convert.rs`, `resample.rs`, `colour.rs`)

- `convert(img, opts)` returns a `Conversion<Screen>`.
- `convert_hicolour` returns a `HiColourScreen`.
- `convert_ulaplus` returns a `UlaPlusScreen`.
- `convert_bitmap(img, w, h, opts)` returns a `Bitmap` of any size, for sprite sheets and tile sets.
- `Prepared::new(img, w, h, opts)` / `Prepared::screen` does the resampling once. Its `to_screen`, `to_hicolour`, `to_ulaplus` and `to_bitmap` methods then quantise, so moving a slider re-runs only the cheap part.

`Conversion { result, error: ErrorReport, timings: Timings }`:

- `error.perceived` is the mean Oklab ΔE (x100) between source and result after both are blurred slightly. This is the figure to show users. It is 0 for an exact result.
- `error.pixel` is the same without the blur.
- `error.cells` holds the per-cell perceived error, used for highlighting.
- `timings` holds resample, adjust, palette, choose, dither and metric.

`ConvertOptions` (the defaults suit photos):

| Field | Default | Meaning |
|---|---|---|
| `fit` | `Contain` | `Stretch`, `Contain` (letterbox), `Cover` (crop), `Original` (1:1, centred), `Region { x, y, width, height }` (a source rectangle fills the target: the UI's crop/zoom) |
| `filter` | `Lanczos3` | `Nearest`, `Box`, `Triangle`, `CatmullRom`, `Mitchell`, `Lanczos3` |
| `background` | black | Colour behind transparent pixels and the letterbox |
| `adjust` | identity | `brightness` (-1..1), `contrast` (scale around mid-grey), `saturation` (0 = grey), `gamma` (>1 brightens) |
| `colour_space` | `Oklab` | `Oklab`, `CieLab`, `Srgb` (naive, for comparison) |
| `luma_weight` | 1 | Weight of lightness against chroma in distances |
| `dither` | `None` | `None`, `Bayer2`, `Bayer4`, `Bayer8`, `FloydSteinberg`, `Atkinson` |
| `dither_noise` | 0.2 | Penalty on mixing distant colours (see below) |
| `diffusion`, `serpentine` | 1.0, true | Error-diffusion strength and scan direction |
| `attributes` | `PerCell` | `Global(None)` picks the best single ink/paper/bright for the whole picture (no clash, monochrome); `Global(Some(attr))` forces one |
| `bright` | `PerCell` | `PerCell`, `Never`, `Always` |
| `colours` | 0xFF | Allowed colours as a bit mask |
| `ink`, `paper` | none | Force a colour in every cell (e.g. paper 0 for black-background game screens) |
| `ink_rule` | `Minority` | Which colour of a cell becomes the ink (set bits): `Minority`, `Darker`, `Lighter` |
| `ulaplus_iterations` | 8 | Palette refinement rounds |

### Sprites, tiles, fonts

- **`Sprite { width, height, data, mask: Option, attrs: Option }`**
  - Rows are `ceil(w/8)` bytes with bit 7 leftmost. Mask bits are 1 for opaque; exports can invert them into the usual AND mask. `attrs` holds one byte per 8x8 cell.
  - `from_ascii` / `to_ascii` (`#` ink, `.` paper, space transparent), `from_image` (with `PixelRules`), `from_bitmap`, `from_screen`.
  - `generate_mask(MaskKind::{Ink, Filled, Outline})` and `padded`.
  - `preshift(s)` and `preshifts(8 | 4 | 2)`: every copy is one byte wider, shift 0 included, so a routine picks copy `x & 7` and draws it at byte `x / 8`.
  - `flip_h`, `flip_v`, `rotate_cw`, `rotate_ccw`, `rotate_180`. `mirror_byte` is there for routines that mirror at run time.
- **`PixelRules`** reads an image.
  - It is built with `ink(c)` (sprite colour), `paper(c)` (mask colour: opaque but not set), `transparent(c)` (key colour), `other(class)`, `tolerance`, `scale` (2 for double-size screenshots; the centre of each block is read) and `with_attributes()`.
  - Alpha below 128 is always transparent.
  - When `other` is `None`, the most common unlisted colour becomes paper and the rest ink, so black-on-white and white-on-black both work unconfigured.
- **`TileSet { tile_width, tile_height, tiles }` and `TileMap { width, height, cells: Vec<TileRef { index, flip_h, flip_v }> }`**
  - `TileSet::from_image(img, 16, 16, Mirroring::Both, &opts)` converts at 1:1 and cuts. `from_bitmap` and `from_screen` do the same from those sources.
  - Tiles are deduplicated, including mirrored copies (`None`, `Horizontal`, `Vertical`, `Both`).
  - Visual dedupe treats two tiles as the same when they look the same, whatever the bits. A cell's canonical form has a clear bitmap for one colour and the lower colour as ink otherwise.
  - `TileMap::to_bitmap` rebuilds the picture. `to_bytes` writes one index byte per cell; `to_bytes_with_flags` writes the index in bits 0-5, horizontal mirror in bit 6 and vertical mirror in bit 7.
- **`Font { first, glyphs: Vec<[u8; 8]> }`**
  - `from_rom` (96 glyphs at 0x3D00), `udg()` (21 from code 144), `from_bytes`/`to_bytes`.
  - `from_image(img, &FontLayout { x, y, columns, count, first, gap_x, gap_y }, &rules)`, with the inverse `render_sheet`.
  - `print(screen, col, row, text, attr)` and `to_sprite`.

### Export (`export.rs`)

`sprite_bytes(sprite, &Layout)` returns the raw binary. `sprite_asm(sprite,
&AsmOptions)` returns source that assembles to exactly those bytes, which
the tests check with `crates/z80-asm`. The other exports are
`preshifted_asm`/`preshifted_bytes` (with a `DW` table of the copies),
`font_asm`, `tileset_asm`/`tileset_bytes`, `tilemap_asm`/`tilemap_bytes`,
`screen_asm` (6912 bytes) and `bytes_asm` (any data). `label()` turns any
name into a valid label.

A `Layout` is `{ order, mask, polarity, attrs }`:

| `Order` | Bytes | Typical routine |
|---|---|---|
| `RowMajor` | line by line from the top, each line left to right | draw a line, `INC H`-style step down |
| `ColumnMajor` | 8-pixel-wide strips left to right, each top to bottom | draw a column, then move right (narrow, tall sprites) |
| `Cells` | 8x8 cell by cell (8 bytes each), cells row by row | UDGs, fonts, tile printers |
| `ScreenOrder` | lines in screen-memory order as if at y = 0 (0, 8, 16, …, 1, 9, …) | blocks copied straight to the screen with `LDIR` |
| `Zigzag` | even lines left to right, odd lines right to left | routines that `INC L` across, then `DEC L` back |

| `MaskPlacement` | Bytes |
|---|---|
| `None` | graphic only |
| `Interleaved` | `mask, data` for each byte position (classic: `LD A,(screen) : AND (HL) : INC HL : OR (HL)`) |
| `InterleavedDataFirst` | `data, mask` |
| `MaskFirst` / `MaskAfter` | the whole mask before / after the whole graphic, in the same order |

With `MaskPolarity::And` (the default), mask bits are 1 for transparent
and the routine draws `(screen AND mask) OR data`. `Opaque` writes 1 for
the sprite. A sprite without a mask is opaque over its width; padding
bits past the width are transparent. `attrs: true` appends the cell
attributes, row by row.

Example (`Layout::MASKED`, comments on):

```
; 13 x 10 pixels (2 bytes x 10 lines), masked
; row-major (line by line, left to right), mask interleaved mask,data (1 = transparent, AND then OR)
ship:
        DB 11111001b,00000110b,11111111b,00000000b ; |     ##      |
        DB 11110000b,00001001b,11111111b,00000000b ; |    #..#     |
```

Line-by-line orders get the ASCII art on each line. Column and cell
orders get it as a block above the data. The radix can be
`BinarySuffix` (`01011010b`, the default), `Binary` (`%01011010`), `Hex`
(`$5A`) or `Decimal`.

**Known assembler issue.** Ferrite's z80-asm lexer reads a `%` directly
after `DB` as the modulo operator, so `DB %0101` fails ("expected an
expression, found '%'") even though `DB 1,%0101` works. Until z80-asm is
fixed, `%` output does not assemble there, so the default is the suffix
form. Every Z80 assembler reads that form, and it shows the same picture.
The export tests check `%` output byte-exactly as soon as the assembler
accepts it.

### Previews (`preview.rs`)

- `preview::screen(&screen, &ScreenView { scale, flash_phase, grid, highlight }, Some(&cells))` draws the screen enlarged, with a cell grid and highlighted cells.
- `clash_cells(&image)` finds cells of an RGBA picture that one attribute cannot show: more than two Spectrum colours, or normal and bright colours mixed. Use it to show clash live while the user paints.
- `error_cells(&report, threshold)` finds cells the converter matched badly.
- `sprite`, `tileset` and `tilemap` take a `SpriteView` (scale, ink/paper or the sprite's attributes, checkerboard or colour for transparency, grid).
- `compare` puts a source and its conversion side by side.
- `overlay` adds a grid or highlight to any render, e.g. hi-colour with `cell_h = 1`.

## Algorithms

**Resampling.**
- The source is turned into premultiplied linear-light RGBA through a 256-entry sRGB table.
- It is filtered separably. When shrinking, the kernel is widened by the scale factor, so a 4000-pixel photo is area-averaged, not aliased.
- Taps past the edge repeat the edge pixel. Output pixels outside the picture, and transparent ones, become the background.
- A 1:1 mapping copies exactly, so pixel art and real Spectrum screens go through bit-exact.

**Adjustments.** Saturation is applied in linear light around luminance.
Brightness and contrast work on the gamma-encoded value, then gamma is
applied (`v^(1/gamma)`). All of them are skipped when at their defaults.

**Colour distance.**
- Distances are squared Euclidean in Oklab by default. CIELAB/100 and naive sRGB are options.
- `luma_weight` scales the L axis.
- Mixing (dithering, diffusion, the metric's blur) always happens in linear light, because that is how a checkerboard averages on a display.

**Cell choice.** For each attribute cell (8x8, or 8x1 for hi-colour), every
allowed pair is tried and the one with the least total error is kept.
- **Candidate pairs.** In standard mode there are 28 unordered pairs per BRIGHT level, 56 in total. Both colours share BRIGHT, and black is the same in both levels. The colour mask, fixed ink or paper, and the BRIGHT mode reduce the set. In ULAplus mode there are 256 pairs: 4 CLUTs x 8 inks x 8 papers.
- **Without dithering**, the error of a pair is Σ min(d(p, a), d(p, b)).
- **With dithering**, a pair is judged by what a dither of the two colours can show. Each pixel is projected onto the segment a-b in linear light, giving the mix fraction t. That is rounded to the dither's levels: 4, 16 or 64 for Bayer, 32 for diffusion. The error is the distance from the pixel to the mix's perceptual coordinates, read from a per-pair table, plus a noise penalty: `dither_noise · t(1−t) · (ΔL² + 3·ΔC²)`.
  - t(1−t) is the variance of a two-colour pattern, so a 50 % mix is noisier than 10 %.
  - Chroma counts triple, because complementary-colour "greys" such as red/cyan look worse than black/white noise of the same size.
  - With the penalty at 0, converters fake low-chroma colours with garish red/cyan or all black/white patterns. At 0.2, grey-purple becomes blue/white and a sunset becomes red/white, which is what a pixel artist would pick.
- **`Global` mode** adds each pair's error over the whole picture and picks one pair for every cell.

**Pixels.**
- **No dither:** each pixel takes the nearer of its cell's two colours.
- **Bayer:** each pixel takes colour b when its mix fraction t exceeds the matrix threshold `(m + 0.5) / N²`. Pure palette colours (t = 0 or 1) never dither, so flat areas stay flat.
- **Error diffusion (Floyd–Steinberg 7/3/5/1, Atkinson 6 × 1/8)** respects the two-colour constraint. The pixel plus its accumulated error is projected onto its cell's segment a-b and clamped to [0, 1]. The output is a if t ≤ 0.5, else b. Only the error along the segment, `(t − choice) · (b − a)`, is passed on. The part the cell's pair cannot show (perpendicular, or beyond an end) is dropped, so errors cannot snowball across cells. Scanning is serpentine by default.

**Orientation.**
- A pair is unordered in standard mode, so `ink_rule` decides which colour is ink. The default `Minority` makes the colour with fewer pixels the ink, which gives sparse bitmaps that suit OR-drawn sprites and compression.
- Cells of one colour always get a clear bitmap with that colour as paper.
- Fixed ink or paper, fixed global attributes, and ULAplus keep their given orientation.

**Timex hi-colour.** The same algorithm with 8x1 cells: 6144 attribute
choices per screen.

**ULAplus palette.**
1. Each cell is split into two clusters (2-means in Oklab, seeded from its darkest and lightest pixels), giving a dark and a light centroid.
2. Cells are grouped into 4 CLUTs by k-means on (dark, light).
3. Per CLUT, 8 inks come from weighted k-means of the dark centroids and 8 papers from the light ones. Each is snapped to the nearest of the 256 GRB332 colours.
4. Alternating refinement follows, for `ulaplus_iterations` rounds. Every cell is assigned its best (CLUT, ink, paper). Every entry moves to the GRB332 colour nearest the Oklab mean of its pixels, which is optimal for the squared-Oklab objective. Unused entries are reseeded from the worst-matched pixels. The best palette seen is kept.
5. The final cell choice and dithering run as above with the requested dither.

All k-means seeding is deterministic (farthest point), so the same input
always gives the same screen.

**Error metric.** Source and result (linear light) are blurred with a
binomial [1 4 6 4 1]/16 kernel (σ ≈ 1 pixel, roughly what the eye does at
normal viewing distance). The metric is the mean Oklab distance x 100
between the blurred images. Unblurred per-pixel error rises with
dithering; the perceived error falls.

## Performance

Measured with `cargo run --release -p zx-gfx --example bench` on a Ryzen 9
9950X, single-threaded, converting a procedural 640x480 landscape:

| Mode | Total | of which: choose | dither | metric | ΔE (blurred) |
|---|---|---|---|---|---|
| resample 640x480 to 256x192, Lanczos3 | 1.9 ms | | | | |
| standard, no dither | 4.1 ms | 0.9 ms | 0.15 ms | 2.4 ms | 18.8 |
| standard, Bayer 4x4 | 10.6 ms | 7.5 ms | 0.2 ms | 2.3 ms | 8.9 |
| standard, Floyd–Steinberg | 11.1 ms | 7.5 ms | 0.7 ms | 2.3 ms | 9.2 |
| hi-colour, Bayer 4x4 | 10.8 ms | 7.7 ms | 0.2 ms | 2.3 ms | 8.8 |
| ULAplus, no dither | 23 ms | 19.5 ms (palette) | 0.2 ms | 2.4 ms | 3.4 |
| ULAplus, Floyd–Steinberg | 54 ms | 50 ms | 0.7 ms | 2.4 ms | 2.4 |

`--out DIR` writes a preview PNG of each mode, and `--png FILE` converts
your own picture. Debug builds of the test suite (opt-level 1) take about
1.6x as long.

## Tests

`cargo test -p zx-gfx` runs these suites (export
`CARGO_TARGET_DIR=…/target/agent-gfx` to keep this crate's build separate):

- **`screen.rs`**
  - Addresses for all 49 152 pixels against the bit-by-bit hardware formula and the Z80 "DOWN HL" routine.
  - `.scr` round trip of the ROM character set printed in assorted attributes.
  - Palette values and FLASH phases, and Timex and ULAplus files and rendering.
  - Every GRB332 value maps back to itself, and PNG round trips.
- **`convert.rs`**
  - Images built from two Spectrum colours per cell convert exactly, with zero error, in every colour space and every dither mode.
  - On the photo, the render always shows at most the cell attribute's two colours, and the reported error matches an independent recomputation.
  - Every dither lowers the perceived error on a gradient and on the photo: Bayer and Floyd–Steinberg to below 0.75x of no dither, Atkinson (which passes on only 6/8 of the error) to below 1x.
  - Conversion is deterministic.
  - BRIGHT handling, including black with bright colours and the Never/Always modes.
  - Global/monochrome mode, fixed paper, the colour mask and the ink rules.
  - Hi-colour respects 8x1 cells and is never worse than standard; ULAplus beats standard by more than 1.6x.
  - Fit modes, exact 2x box reduction, adjustments.
- **`sprites.rs`**
  - Pre-shift pixel and mask correctness for all shifts, and flips and rotations including attributes.
  - Masks for ring, open "C", diagonal and outline shapes, and colour-picked import with transparent key, mask colour and attributes.
  - Tile dedupe with every mirroring mode, rebuilding the picture exactly, and visual dedupe.
  - The font read from an image of the ROM font equals the ROM bytes at 0x3D00.
- **`export.rs`**
  - 2700 generated sources (every order × mask placement × polarity × attributes × radix × line format) assemble with `z80-asm` to exactly `sprite_bytes`.
  - Hand-computed bytes for every layout, the pre-shift address table, the ROM font as source giving the ROM bytes, and tile set, map and screen sources.
- **`e2e.rs`**: results in the real emulator, compared pixel for pixel with this crate's render:
  - Converted `.scr` files loaded into a `zx::Machine`.
  - Both FLASH phases over 40 frames.
  - The ROM printing its own character set with `RST $10`, read back as a font that equals the ROM bytes and the screen memory that `Font::print` produces.
  - Timex hi-colour on the TC2048 (SCLD mode 2 set by a Z80 program).
  - ULAplus with the palette loaded through ports 0xBF3B/0xFF3B.
- **`preview.rs`**: grid and highlight, clash detection, and sprite, tile sheet and map renders.

## Known gaps

- The ULAplus palette search is a heuristic with a local optimum. On
  screens of random Spectrum-colour pairs (105 different pairs) it averages
  2.3 ΔE per pixel, although a perfect 4-CLUT cover exists (4-bit codes per
  colour). On photos it is very good.
- Attribute choice is per cell and does not look at its neighbours, for
  example to prefer the same ink across a sprite or to keep paper
  consistent for game backgrounds. Use `paper`/`ink` to force it.
- No multicolour (8x2 or 8x4 rasters), no Timex 512x192 hi-res, no
  Pentagon 16-colour or GigaScreen modes.
- Rotating or flipping sprites whose width or height is not a multiple of
  8 moves attribute cells approximately; pixels and masks are exact.
- Conversion is single-threaded; it has not needed more.
