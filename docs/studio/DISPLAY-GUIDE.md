# Ferrite's picture: a guide

How to make Ferrite's picture look the way you remember it, and suit the
screen you have. Everything here lives in the **Video** menu. For the
design and the reasoning behind each effect, see `docs/studio/CRT.md`.

Every change shows at once. Your settings stay in Ferrite's own settings
file. Ferrite never changes your monitor's settings: refresh rate, HDR
and variable refresh are all set in your system or monitor.

## 1. Start with a preset

**Video > Presets** shows a gallery of TVs and monitors, each with a
picture. One click applies it. If you then change a setting, the menu
says **Custom (based on …)**, and **Back to …** undoes your changes.

| Preset | What it is | When to use it |
|---|---|---|
| Portable TV through the aerial (1982) | A small colour portable on the aerial lead: soft, a little noisy, colours bleed | The picture many people first saw in 1982 |
| Family TV through the aerial | A living-room TV on the aerial lead, as most people saw it | The everyday 1980s look; colour clash softened as a TV softened it |
| Composite colour monitor | A home-computer monitor on a modified composite output | A clean period picture that keeps the composite colour blending artists relied on |
| TV through RGB SCART (128K, +2) | RGB straight into a European TV | Crisp colours on a real tube |
| Aperture-grille TV (Trinitron style) | A flat-faced 1990s TV with vertical stripes and two faint support wires | A bright, punchy late-tube picture |
| Aperture-grille RGB monitor | A quality RGB monitor, fine stripes, curved left to right | The sharpest period picture at 1440p or 4K |
| Professional video monitor | A broadcast studio monitor: thin, strong scanlines, nearly flat glass | Crisp scanlines on a 4K or HDR display |
| Clean modern | No tube: crisp pixels, smoothly scaled, the full border | Any display; seeing every pixel exactly. **The default** |
| Upscaler scanlines | Whole-number scaling with flat dark lines | The look of a Spectrum Next or an HDMI upscaler |

## 2. The controls

**Video > Filter** picks the basic method: **Sharp (nearest)**, **Smooth
(sharp bilinear)**, **CRT** and **PAL TV (composite)**. Only CRT and PAL
TV draw a tube; only PAL TV models a composite or aerial connection. A
setting that needs another filter says so and offers a button to switch.

**Video > Picture settings**, grouped by what they model. Each control's
tooltip says when you'd want it.

* **Connection** (PAL TV): **Colour bleed** (how far colour spreads
  sideways; 1 is a typical PAL TV) and **Aerial interference** (snow, a
  faint ghost and a rolling hum bar; 0 is a clean cable).
* **Screen** (CRT, PAL TV): **Scanlines**, **Phosphor mask** (None,
  Aperture grille, Slot mask, Shadow mask), **Mask strength**, **Mask
  pitch (TVL)** (0 is the older fixed mask), **Panel stripe order**,
  **Bright colours** (keep the mask, or keep the brightness), **Support
  wires**, **Glow**, **Curved glass** and **Darker corners**.
* **Beam and light**: the beam's width for dark and bright colours, how
  glow works (adds or spreads light), **Halation** and its reach,
  **Picture breathing**, and **Afterglow** with its time in ms (phosphor
  persistence).
* **Shape and room**: **Glass shape** (spherical or cylindrical),
  **Rounded corners**, **Overscan (%)**, **Colour fringes** and
  **Fringes at the edges** (convergence), **Room light** (light on the
  glass).
* **Signal and TV controls** (PAL TV): the colour decoder, sharpness,
  **Colour bias (Issue 1-2)**, **Picture detail (MHz)**, **Jail bars**,
  and **The TV's controls**: brightness, contrast, saturation, tube gamma
  and the non-bright level.
* **Motion**:
  * **Blend flickering pixels**: Off, **Where pixels alternate** (the
    default for new users; GigaScreen pictures and three-colour tricks
    show their mixed colour, steady) or Always (also smooths sprites
    that flicker at 25 Hz, with a faint trail).
  * **Motion clarity (100 Hz and faster displays)**: Off (the default),
    **Black frame insertion**, or **Rolling scan (beam simulator)** with
    its **Brightness (gain)**. See section 4 first.
* **Bezel**: a TV or monitor front drawn around the picture, in play mode
  and full screen only (the studio keeps the space for its panels).
  **None** (the default), **Portable TV** (thick dark plastic), **Family
  TV** (a wide brown frame) or **Monitor** (a thin beige frame), with
  **Reflection** (the picture mirrored on the sloping edge), **Glare** (a
  soft highlight on the glass) and **Ambient light** (the frame takes a
  little of the picture's colour). The picture shrinks to fit inside it.

When your settings match no preset, **Reset the screen and connection**
puts the screen and connection settings back to the ones Ferrite started
with.

Also in the Video menu: **Integer scaling**, **Pixel aspect** (PAL TV or
square), **Border** (Full, Normal, Small, None), **Fullscreen** (F11) and
**Vsync**.

## 3. Your monitor

* **Refresh rate.** The Spectrum makes 50 pictures a second. A 50 Hz
  display mode shows every one exactly once: no judder. A 100, 150 or
  200 Hz mode works as well, and allows motion clarity (section 4). Set
  the mode in your system's display settings; on Wayland the compositor
  decides (Ferrite cannot set it).
* **Vsync.** Keep **Vsync (FIFO)** and, under **Sync to display**,
  **Automatic (50 / 100 Hz displays)** (Video > Vsync). On a 50 Hz multiple Ferrite then locks to the display
  ("Locked to the display" in that menu). On 60 Hz the usual 50-on-60
  judder remains; a 50 Hz mode fixes it.
* **Variable refresh (VRR, FreeSync, G-Sync).** With VRR the display can
  follow the Spectrum's 50.08 Hz. Black frame insertion and the rolling
  scan cannot work with it. (Ferrite's VRR detection and pacing are a
  later unit, D10; see CRT.md.)
* **HDR.** Not in Ferrite yet (unit D11). In SDR, masks dim the picture;
  the **Bright colours: Keep the brightness** choice trades a little mask
  for brightness.
* **Resolution and masks.** Fine masks need pixels: 1440p or 4K shows an
  aperture grille well, 1080p shows coarser masks best. The **Mask pitch**
  control says when the window is too small for the pitch chosen.
* **OLED and unusual panels.** Many OLED panels do not use RGB stripes:
  set **Panel stripe order** to **Mono (OLED, rotated screens)**, or
  **BGR** for a BGR panel, so the mask does not fight the panel's own
  subpixels.
* **Brightness.** Masks and scanlines take light away. Turn the monitor
  up, or lower **Mask strength**.

## 4. Flicker safety

**Black frame insertion** and the **Rolling scan** make the picture
flicker at 50 Hz, as a CRT did. **If you or anyone watching is sensitive
to flashing light (photosensitive epilepsy), do not turn them on.** The
first time you choose one, Ferrite shows this warning and does nothing
until you press **I understand: turn it on**.

* **What they do.** On a 100, 150 or 200 Hz display, each Spectrum frame
  covers 2, 3 or 4 refreshes. Black frame insertion shows the frame on one
  refresh and black on the others; the rolling scan sweeps a simulated
  beam down the picture over the frame. Both make moving things look
  sharper, as on a tube, and both make the picture darker. The rolling
  scan's **Brightness (gain)** (0.5-0.8) sets how much light it gives:
  higher is brighter, with a little more blur.
* **When they switch themselves off.** They need display sync: a 100,
  150 or 200 Hz display, **Vsync (FIFO)**, the window visible, no
  variable refresh. Otherwise, and while paused, the picture is shown
  normally and the settings say why ("off: needs display sync …"). The
  Statistics overlay (Shift+F12 in play mode) shows a **motion** line:
  the mode, the rate, and any vertical blanks missed.
* **LCD image retention.** On some LCDs, black frame insertion at 100 or
  200 Hz can leave a faint temporary image. Ferrite moves the lit refresh
  every minute to prevent it. If you see retention anyway, turn black
  frame insertion off; the image fades within minutes.
* **What only you can check.** These were tested here only in
  headless runs (the logic, the timing and the GPU output of each
  refresh). Whether motion looks right, and whether any refreshes are
  missed, needs your 100/120/144 Hz or faster monitor; see CRT.md §14,
  D9.

## 5. The web version and a release's page

The web version (`ports/web`) has the Sharp, Smooth, CRT and PAL TV
filters but not yet the newer settings (unit D13). A game's release page
can play the game in the browser (Release > **Playable**); see
`ports/web/README.md`.
