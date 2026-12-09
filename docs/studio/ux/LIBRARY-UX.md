# Library pane: UX target (user, 2026-12-07: "make a lovely UX")

One design for the whole pane. Two jobs build it: local folders, and the
local catalogue with covers. A polish pass then makes it whole.
Everything stays egui, in Ferrite's existing style and spacing.

## Layout

* **Sources on the left.** A narrow column, collapsible when the pane is
  narrow:
  * My folders, one row per folder, with its title count;
  * Catalogue, with its date, or "Get the catalogue";
  * Favourites;
  * Recent.

  "+ Add folder…" sits at the bottom of the list.
* **Search across the top.** One box with a placeholder ("Search titles,
  publishers, authors…") and the key `/` to focus it. Filter chips go
  under it: machine (48K, 128K, …), genre, years, "Free to download",
  "In my folders". A sort menu and a "Surprise me" (random) button sit at
  the right.
* **Results grid in the middle.** Cards adapt to the pane's width, and
  the result count and the on-screen range stay above the gallery. A single
  scrollbar covers all matches in the installed catalogue. **Grid** and
  **List** switch between pictures and compact rows. **Display** controls
  picture type and size. **Filters** shows the search options, and
  **Catalogue settings** in Sources holds update and cache controls.
  * A card has the picture (loading screen or cover, per the setting), the
    title, then year and publisher in weaker text. Small badges show
    48K/128K, AY, joystick and "Your file" (local).
  * Hovering lifts the card slightly and shows a ▶ Play button.
  * The list view shows the same facts in columns.
* **Details on the right, or as an overlay when narrow.**
  * A large cover (click to flip between front and back, and open full
    size), a strip of screens (loading, in-game), and the facts: year,
    publisher, authors, genre, machine, controls, players.
  * **▶ Play** is the one primary button. Under it is the list of files
    (with the best file chosen and marked), Download, ☆ favourite, and
    "Open on Spectrum Computing".
  * The distribution reason is shown kindly when a title cannot be
    downloaded.

## Pictures

* **Spectrum screens** are drawn with crisp pixels: nearest-neighbour,
  integer scale where possible, the PAL aspect option respected.
  **Cover scans** are drawn with smooth scaling.
* **Thumbnails come from the cache** (see the cover cache rules). While
  one loads, a calm placeholder shows the title's initials on a
  Spectrum-colour stripe, so there is no blank flicker. A gentle fade-in
  happens when it arrives.

## States, each designed rather than an error string

* **First run with no catalogue and no folders:** two friendly cards.
  * "Add a folder of your games". It says what it does and has a button.
  * "Get the catalogue (27 MB, from ZXDB on GitHub)". It explains, in one
    short sentence, what it is and that it is only downloaded when you
    click.
* **Downloading or indexing:** a progress bar with its stage ("Downloading
  12 / 27 MB", "Reading 44,896 titles…") and Cancel. You can keep
  browsing your folders meanwhile.
* **No results:** suggest removing a filter, or show near matches.
* **Offline or a service down:** a plain banner saying what still works
  ("Showing your folders and cached pictures; the ZXInfo service is not
  answering (502)").

## Feel

* **Keyboard:**
  * arrows move through the grid;
  * Enter plays;
  * Space opens the details;
  * Esc clears the search or closes the details;
  * `/` focuses the search.
* Everything can be reached without the mouse, with accessible labels
  (accesskit) on cards and buttons.
* **Fast:** search updates as you type with no stutter, and thousands of
  titles scroll smoothly (virtualised grid). The emulator never waits on
  the Library.
* **Wording:** short, warm and plain, with no jargon in the main view.
  Technical detail goes in tooltips.
* **State is remembered:** the source, search, filters, view and size
  persist across restarts.

## Proof

Screenshots go in `docs/studio/ux/library/` for every state above, at a
narrow and a wide pane width, made with UI scripts.
