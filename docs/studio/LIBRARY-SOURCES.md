# Library sources: research (2026-12-07)

The user reported that the Library pane's online services fail with 502s,
and asked whether the services have downloadable games at all. They also
asked for local folders in the Library.

## What fails, and why

The Library has one online source. Search and details come from the
ZXInfo API (`https://api.zxinfo.dk/v3`), a public front end to ZXDB.
Files are fetched from the ZXDB mirrors: Spectrum Computing, World of
Spectrum Classic and zxinfo.dk/media. The API is down; Ferrite's code
is not at fault.

| Service | Result today |
|---|---|
| `api.zxinfo.dk/v3/...` (search, games, `/v3/`) | **502 Bad Gateway** from nginx, after about 3 s, with any user agent |
| `zxinfo.dk` website | 200, but it depends on the same API |
| `internal.zxinfo.dk/v3`, reported as the API's new address | does not resolve |
| `spectrumcomputing.co.uk` entry pages | 200 |
| `worldofspectrum.net` | 200 |
| `zxart.ee/api/...` | 200, JSON |

Others report the same API outage on GitHub (issues from October 2026:
"api.zxinfo.dk answered 502" on every path, while the website stays up).
A pull request in another project says the API moved to
`internal.zxinfo.dk/v3`. That host does not resolve from here, so the
move is unconfirmed.

## Which sources have downloadable games

* **ZXDB itself** (`github.com/zxdb/ZXDB`). One file, `ZXDB_mysql.sql.zip`
  (27 MB), holds the whole catalogue: entries, releases, `downloads` (the
  files of each entry and release, with their paths on the mirrors), and
  the availability of each entry ("Available", "Distribution denied",
  "Not archived (available elsewhere)", ...). There is a script to
  convert it to SQLite. This is the data the ZXInfo API serves, so with a
  local copy Ferrite needs no API:
  * search runs locally and offline;
  * files of "Available" entries still come from the Spectrum Computing
    and WoS mirrors, as now;
  * the same data could also serve the pending catalogue lookup that
    identifies tapes.

  The repository states no licence. The plan would be for Ferrite to
  download the file when the user asks, never to bundle it. How many
  entries are "Available" can be counted once it is downloaded, which
  needs the user's yes.
* **ZX-Art** (`zxart.ee/api`). A working JSON API with 23,626 Spectrum
  games ("zxProd"). Their releases carry the file itself (for example a
  `.tzx.zip`) and the hardware they need (128K, AY, Kempston, ...). But
  each game has a `legalStatus`, and samples of 500 games show it is
  almost always "unknown" (437-485 of 500). "allowed",
  "allowedzxart" and "donationware" are a few percent, mostly recent
  homebrew. Under the Library's rule (download only what its owner
  permits), ZX-Art adds only those few, but it is good for modern
  homebrew, screens and metadata.
* **Spectrum Computing** has no documented JSON API. Scraping its pages
  would be fragile, so it stays a file mirror.
* **World of Spectrum Classic**: a file mirror, as now.
* **archive.org** (TOSEC sets): distribution status unclear. Not used.

## Recommendation

1. **Local folders** in the Library: add or remove folders, scan them,
   search them, show loading screens, and play with machine detection.
   Local files need no permission rule.
2. **Replace the ZXInfo API with a local ZXDB.** A "Download the
   catalogue (27 MB)" button fetches it from GitHub when the user asks,
   and an update check offers newer ones. Search runs locally, and
   "Available" files download from the mirrors as now. ZXInfo stays as an
   optional source that is used again when it answers.
3. **ZX-Art as a second source**, only for titles with a permitted
   status. This one is optional.
4. Show a clear message when a service is down ("ZXInfo is not answering
   (502)"), not a bare failure.

## Decision (user, 2026-12-07, about 13:20: "I'll take your recommendation")

* Local folders: running.
* Local ZXDB: approved, including the download. `ZXDB_mysql.sql.zip`
  was fetched for development; it now lives outside the project, in
  `/root/thingy/dev-data/zxdb/` (moved 2026-12-07 15:00). It is never
  bundled; Ferrite downloads it on the user's click. Counts in this copy:
  44,896 entries, **32,458 "Available"** (72 %), 5,569 MIA, 1,439 not
  archived, 505 denied and 193 denied because still for sale. Games
  alone (adventure, arcade, casual, strategy, sport and so on): about
  17,200 of 22,500 are "Available".
* ZX-Art: later, optional.
* **Constraint (user, 2026-12-07, about 13:30): "I would rather not
  distribute or embed a DB."** No ZXDB data goes in the binary or the
  project: no embedded tables, no checked-in index or extracts, and
  only handmade test fixtures. The catalogue is downloaded only on the
  user's click into their cache, and can be removed there. Confirmed by the user: "yes download/update on customer click".

## Sources

* https://github.com/dglazkov/zx-spectrum/issues/6 and /issues/5 (the
  502 reports), /issues/7 (search without api.zxinfo.dk)
* https://github.com/Gemba/skyscraper/pull/273 (the reported move to
  internal.zxinfo.dk)
* https://github.com/thomasheckmann/zxinfo-api-v3 (the API)
* https://github.com/zxdb/ZXDB (the database, README)
* https://zxart.ee/api (checked directly)

## Local folders (built 2026-12-07)

The Library's sources column lists **My folders** above the catalogue.
`[library] folders = [...]` in `ferrite.toml` holds them (empty by
default; older configs load unchanged). "+ Add folder…" picks one, ✖
removes it (the files stay), ⟳ rescans.

* **Scan** (`crates/ferrite/src/folders.rs`, a worker thread): every file
  Ferrite opens (tap, tzx, pzx, csw, wav, z80, sna, szx, slt, dsk, trd,
  scl, fdi, udi, mdr) and the Spectrum files inside zips. Folders are
  only read. `.sp` is not listed: Ferrite does not open it yet.
* **Index cache**: `<data dir>/library/folders/<hash>.json`. The cache
  shows at once on start; the background rescan reuses every record
  whose file kept its size and time, and opens only new or changed
  zips.
* **Titles**: zx-sweep's TOSEC parser and ranking. Files of one work are
  grouped (title without version or side, year, publisher; re-releases
  join their original), best first: plain dump, 48K, whole tape or
  side A, TZX.
* **Pictures**: a tape's first 6912-byte block, or a snapshot's screen
  memory (.sna, .z80, .szx), from up to four of the title's files. Disks
  get a placeholder (initials and a Spectrum stripe).
* **Play** opens the file as File > Open does, so the machine is detected
  from it. A zip member goes through the same detection.

Timing on the user's collection (64,096 files in 13,937 folders, no zips,
page cache warm): first scan 94 ms, grouping 95 ms (16,616 titles), cache
7.8 MB (11 ms to load), rescan with nothing changed 116 ms, a search
under 1 ms. A cold disk will be slower: the scan is one `stat` per file.

Screenshots: `docs/studio/ux/library/` (scripts in `scripts/`). Run each
with an isolated HOME/XDG and a config that lists a small copy of a
collection:

```
HOME=$T/home XDG_CONFIG_HOME=$T/config XDG_DATA_HOME=$T/data \
ferrite --headless --no-audio --ui-mode studio --size 1600x1000 \
  --config $T/ferrite.toml --script library-folders-search.txt --script-out OUT
```

where `$T/ferrite.toml` is:

```
[ui.layout]
picture_folded = true
[library]
folders = ["/path/to/a/copy"]
```

Use `--size 1000x1000` for `library-narrow.txt`, and a config without
folders for `library-first-run.txt`.

## What was built (2026-12-07): the local catalogue

The Library now searches a local copy of ZXDB. The ZXInfo API is only a
fallback, used when no catalogue has been downloaded (and only if it
answers).

### Pieces

* `crates/zx-library/src/sql.rs`: a streaming reader of MySQL dumps.
  It reads `CREATE TABLE` (for column names) and single-row or multi-row
  `INSERT INTO`, with or without a column list. It decodes backslash
  escapes, doubled quotes, `NULL`, `_charset'…'` and CRLF or LF line
  endings. Unwanted tables are skipped whole, and nothing is executed.
  Bad input gives an error with a line number, never a panic; there are
  limits on value length, column count and statement size.
* `crates/zx-library/src/zxdb.rs`: the catalogue.
  * It reads the zip directly: its own reader for the central directory,
    then a streaming inflate (`flate2`, already used by ureq). Zip64 and
    methods other than store/deflate are refused.
  * It keeps the needed tables: entries, releases, downloads, filetypes,
    extensions (the format names), availabletypes, genretypes,
    machinetypes, schemetypes, sourcetypes, languages, labels, authors,
    publishers, aliases, scores, tags with members (controls `Q`,
    features `F`), notes (remarks `R`, known errors `E`) and relations
    (`h` requires hardware, `m` mod of).
  * It writes a compact index.
  * It maps the rows onto the existing `Entry`, `Summary` and
    `SearchPage` types, so `pick.rs` and the pane work unchanged. The
    program file types (tape, snapshot, disk, cartridge, covertape and
    bugfix tapes) go under the releases, and the rest become additional
    downloads. Screens come from the loading/running screen downloads.
    Covers come from the inlay scans (below).
* Search covers titles, aliases (re-release and translated titles),
  publishers of any release, and authors. Words match at word starts;
  accents are folded. All the `Query` filters work: machine, genre (and
  "GAMES"), years, only available, every sort, paging and random.
  Hardware and books are left out, as the API's `contenttype=SOFTWARE`
  did. Ranking: an exact title, then a title prefix, then all the words
  in the title, an alias, then people. Mods rank below originals; ties
  go to the better-known title (more votes).
* Source selection, in `Library`. `search`, `random` and `details` use
  the local catalogue when there is one; it is loaded lazily from the
  cache on first use, on a worker thread. Otherwise they use the API, as
  before. `download` re-checks the record through `details`, so **the
  distribution rule is unchanged**: only "Available" entries, only their
  own files, and only from the ZXDB mirrors (`/pub/` and `/zxdb/` on
  Spectrum Computing, WoS and zxinfo.dk/media; never `/denied/` or
  remote links).
* Cache layout (in the user's cache dir only):

  ```text
  zxdb/ZXDB_mysql.sql.zip   the dump as downloaded, kept to rebuild the index
  zxdb/catalogue.idx        the index: magic "FZXDBIDX", version, length, FNV-1a checksum
  files/<mirror path>       games, screens, cover scans (keyed by mirror path)
  thumbs/<id>/<kind>.thumb  card pictures (screen or cover), RGBA, made by the frontend
  ```

  A missing, damaged or older index is rebuilt from the kept zip. A
  download goes to `.part` and replaces the current catalogue only once
  it has been read and indexed, so a cancel or a failure keeps the old
  one.
* Download and update: `Library::download_catalogue` fetches
  `https://github.com/zxdb/ZXDB/raw/master/ZXDB_mysql.sql.zip`. It runs
  only on the user's click, through a separate HTTP client that may only
  reach github.com, raw.githubusercontent.com and
  media.githubusercontent.com (the mirrors' client cannot be redirected
  there). It reports progress and can be cancelled.
  `check_catalogue` sends a HEAD request and compares the ETag, else the
  size. `remove_catalogue` deletes the whole `zxdb/` directory. The
  `offline` setting blocks the download and the check.
* Covers: the inlay scans (`Inlay - Front/Back/Side`, and the
  `ZX Interface 2 cartridge box scan`) are now `FileKind::Inlay`. They
  are also listed in `Entry::covers` and `Summary::covers` (a `Cover`
  has a side, a mirror path and a format, front first; PDF scans are
  left out). `Library::cover` and `hit_cover` fetch them the way screens
  are fetched: on view only, from the mirrors, into the cache. They are
  decoded with the existing `imageio` (PNG, GIF and JPEG: no new crate).
* Image cache: screens, covers and card pictures are capped at 256 MB by
  default (`[library] image_cache_mb`). Reading an image marks it as
  used, and the least recently used go first. Games are never evicted.
  A failed image fetch is remembered (10 min for a 404, 60 s for other
  errors; offline does not count), so the mirrors are not asked again
  and again. The per-host pause in `net.rs` is unchanged. Only the shown
  entry and the visible page of thumbnails are fetched.
* Ferrite:
  * `LibraryService` gains catalogue jobs (open, download, check,
    remove, cancel), with progress, and the cover replies.
  * The thumbnailer uses the cached card picture first, and otherwise
    makes and stores one. Screens stay 256 × 192 for crisp scaling;
    covers are scaled to at most 256 px and drawn smooth.
  * In the pane (`ui/library.rs`, in the hooks of `library_layout.rs`):
    * the catalogue row and its note (date and count, or "Get the
      catalogue");
    * the first-run card;
    * the catalogue banner: "Download the catalogue (27 MB, from ZXDB on
      GitHub)", progress by stage with Cancel, the date, size and
      counts, "Check for a newer catalogue", "Remove the catalogue",
      "Clear cached images (N MB)" and the card picture choice
      (`[library] thumbnail_picture = "screen" | "cover"`);
    * in the details, the front cover beside the facts. Clicking it
      flips to the back, and ⛶ opens both full size.
* Dev tools (no network): `cargo run -p zx-library --example zxdb_index
  -- ZIP CACHE [SEARCH…]` installs a catalogue from a zip on disk and
  times it. `--example zxdb_load -- CACHE [SEARCH]` opens one.

### Measurements (this machine, the 2026-12-01 dump)

| Step | Time / size |
|---|---|
| Unzip, parse (143 MB of SQL), map and write the index (release build) | 0.69-0.75 s |
| The same in the debug test build | 0.75 s |
| Index file | 14.5 MB (`catalogue.idx`) next to the 27.1 MB zip |
| Loading the index at start (release) | 50-55 ms; 82 ms in debug |
| A search over 44,896 entries | about 4-5 ms |
| Counts | 44,896 entries, 32,458 Available (matches the research above) |
| File links | 151,790 on the mirrors, 5,785 elsewhere or `/denied/` |
| Available entries with a playable file | 27,553 |
| Entries with a front cover scan | 8,211 |

The real-dump test compares the local mapping with the five recorded
ZXInfo responses in `tests/fixtures`. Their files (paths, formats and
types), years, availability, machine, genre and best file all match.

End-to-end downloads (the one network test, run once with
`--ignored`; 2 s apart, Ferrite's user agent): Horace Goes Skiing,
The Chess Player, Hungry Horace, Planetoids (a cartridge `.rom`) and
Space Raiders. All five came from spectrumcomputing.co.uk on the first
mirror, one request each, and all load into the 48K machine.

### What the user asked for, and how it is met ("no DB distributed or embedded")

1. Nothing of ZXDB is in the binary: no `include_bytes!` of its data and
   no generated tables. The only `include_str!` is the handmade test
   fixture, in a test.
2. Nothing derived from ZXDB is in the project: no index, no row lists,
   no golden files. The development download sits outside the project
   (`/root/thingy/dev-data/zxdb/`), untouched.
3. The fixture `crates/zx-library/tests/fixtures/zxdb_mini.sql` is
   handmade, with invented titles, labels and files, in the dump's
   format.
4. The real-dump test reads `$ZXDB_DUMP` or `/root/thingy/dev-data/zxdb/`
   only if a dump is there, and
   writes only to the system temp dir.
5. At runtime, the dump and the index live only in the user's cache dir.
   They are downloaded only on a click, and "Remove the catalogue"
   deletes both.

### Left to do

* Cover matching for local-folder titles (by title, year and
  publisher); the hook is not agreed yet.
* The polish pass (LIBRARY-UX.md):
  * move the "Cards" choice next to the size slider;
  * fade-in of arriving thumbnails;
  * the integer-scale and PAL-aspect rule for screens on cards;
  * a confirm step for Remove;
  * a proper play-after-details for card ▶ Play.
* `check_catalogue` has not been run against GitHub (no network use
  beyond the five files). It is covered only by the ETag/size compare.
* Headless runs ignore `--library-cache`, so the screenshot scripts use
  the default cache under an isolated `XDG_CACHE_HOME`.
