# zx-library

The game library behind Ferrite's "browse the catalogue" feature. It searches
the ZX Spectrum catalogue (ZXDB), shows details, screens and covers, downloads
the titles whose distribution is permitted, and picks the file and machine
settings to play them with.

The catalogue is a local copy of ZXDB once the user has asked for it
(`download_catalogue`: `ZXDB_mysql.sql.zip` from github.com/zxdb/ZXDB, about
27 MB, read by a streaming SQL-dump parser and kept as an index in the cache
dir; `remove_catalogue` deletes both). Without one, the ZXInfo API is used if
it answers. Nothing of ZXDB is bundled. See `docs/studio/LIBRARY-SOURCES.md`.

```rust
let p = CatalogueProgress::new();          // share with the UI: p.get(), p.cancel()
let info = lib.download_catalogue(&p)?;    // only on the user's click
lib.install_catalogue(zip_on_disk, &p)?;   // the same from a file (tests, dev tools)
lib.catalogue_info();                      // Some(date, size, entries, available...) or None
lib.check_catalogue()?;                    // HEAD: UpToDate | Newer { size }
let cover = lib.cover(&entry, CoverSide::Front)?;   // inlay scans, cached like screens
lib.set_image_cache_cap(256 << 20);        // screens, covers, card pictures: LRU-capped
```

All calls block: run them on worker threads. `Library` is `Send + Sync`
(share it with an `Arc`). Every returned type is plain owned data
(`Clone + Debug`).

## API

```rust
use zx_library::*;

let lib = Library::new(platform_cache_dir.join("library"));

// Search (one page).
let page: SearchPage = lib.search(&Query {
    text: "horace".into(),
    machine: MachineFilter::Spectrum48K, // Any | Spectrum48K | Spectrum128K | Plus3 | Pentagon
    genre: Some("Arcade Game".into()),   // see GENRE_TYPES; "GAMES" = every game genre
    year_from: Some(1983), year_to: Some(1986),
    only_available: true,                // only titles that can be downloaded
    sort: Sort::Relevance,               // Relevance | Title | Year | YearNewest | Score
    page: 0, page_size: 20,              // 0-based page, size 1..=50
})?;
// page.total, page.hits: Vec<Summary> (id, title, year, publishers, genre,
// machine_type, availability, score, votes, screens, web_page)

let entry: Entry = lib.details(&page.hits[0].id)?;          // "26600" or "0026600"
let shot: ScreenData = lib.screen(&entry, ScreenKind::Loading)?; // .scr (6912 bytes) if any, else PNG/GIF
let thumb = lib.hit_screen(&page.hits[0], ScreenKind::Running)?;
let settings: Settings = lib.recommended(&entry); // model, joystick, needs
if let Some(file) = lib.best_file(&entry) {
    let dl: Download = lib.download(&entry, file)?;    // Err(NotDistributable) unless "Available"
    machine.load_file(&dl.file_name, &dl.bytes)?;     // zips are unzipped by the machine
}
let pokes: Option<GameFile> = lib.pokes(&entry);         // download() it too
let manual: Option<GameFile> = lib.instructions(&entry);
let surprise: Vec<Summary> = lib.random(&Query { only_available: true, ..Query::default() }, 5)?;
lib.set_offline(true); // serve everything from the cache only
lib.set_min_interval(Duration::from_secs(1)); // batch jobs: at most one request a second, all hosts together
```

`Entry` carries id, title, year, publishers, authors, genre (+ type and
subtype), machine type, availability, score and votes, controls, required
hardware, ZXDB features, players, language, remarks, known errors, the files
of every release (`GameFile`: path, size, kind, ZXDB type and format, origin,
comments, loader, release, publisher), screens, additional downloads
(instructions, POKEs, maps, inlays, music...) and the Spectrum Computing page
(`https://spectrumcomputing.co.uk/entry/<id>`).

`best_file`, `recommended`, `pokes`, `instructions` and `model_for_machine`
are also free functions (pure, no network).

Errors (`LibError`, `Clone`): `Network`, `Http { status, url, retry_after }`,
`NotFound`, `NotDistributable { reason, web_page }`, `Parse`, `Io`.

### Settings

`Settings { model, joystick, needs }`, values in `zx_library::model`,
`joystick` and `needs`:

| ZXDB machine type | model |
|---|---|
| ZX-Spectrum 16K | `16k` |
| ZX-Spectrum 16K/48K, 48K (and anything unknown) | `48k` |
| ZX-Spectrum 48K/128K | `128k` (runs on both; the 128K gets the AY music / full version) |
| ZX-Spectrum 128K, 128 +2, 128K (load in USR0 mode) | `128k` (USR0: `needs` gets "USR 0 mode") |
| ZX-Spectrum 128 +2A/+3, +2B, +3 | `plus3` |
| Pentagon 128, Scorpion | `pentagon` |
| Timex TC2048, Timex TC2048/Tx2068 | `tc2048` (`zx::Model::TimexTc2048`: a 48K cannot show its screen modes) |

The chosen file can override it: a +3 disk image means `plus3`, a TR-DOS
image means `pentagon` plus "Beta Disk (TR-DOS)". Other machines (Timex
TS2068, ZX-Spectrum Next, ...) get a "<machine> (not a ZX Spectrum model)"
note in `needs`.

Joystick, from `controls` (and joystick hardware in `requiresHardware`), in
this order of preference: Kempston Joystick → `kempston`; Interface 2 (right)
→ `sinclair2`; Interface 2 (left) → `sinclair1`; Cursor → `cursor`; Fuller
→ `fuller`; none (keyboard / redefinable keys only) → `None`. The names
follow `zx::JoystickKind`: `sinclair1` is the Interface 2 *left* port (keys
6-0), `sinclair2` the *right* port (keys 1-5), which is what ZXDB's
"Interface 2 (right)" titles read.

`needs`: required hardware mapped to Kempston mouse, AMX mouse, AY (an AY on
a 16K/48K: "AY Sound"/"AY Speech" feature of a 48K title, Melodik, ZonX),
TurboSound, SpecDrum, Fuller Box, ULAplus, Multiface, Interface 1, Currah
µSpeech, Light gun, DivMMC, ZX Printer, Beta Disk (TR-DOS); features
"ULAplus Support" → ULAplus and "Lenslok Protection" → Lenslok; other
hardware is passed through with its ZXDB title.

### Which file is played (`best_file`)

Only program files are candidates (tapes TZX/TAP/PZX/CSW/WAV, +3 DSK,
snapshots Z80/SZX/SNA, Interface 2 ROMs, TR-DOS TRD/SCL; not Microdrive,
Timex DOCK, ...). For a distributable entry, only files on the ZXDB mirrors.
They are ranked by, in order:

1. not a variant: demos/previews (+100), second sides/parts/tapes/disks
   (`Side B`, `Part 2`, `Tape 2`...: +50), hacks/cracks/trainers/cheats/
   unofficial (+30), the version for the other model (`48`/`128` in the name:
   +10), alternative dumps (`Name_2.tzx`, "alt": +5);
2. format for the recommended model: TZX > TAP > PZX > CSW/WAV > snapshot
   (Z80/SZX > SNA) > +3 disk > cartridge > TR-DOS for 16K/48K/128K titles;
   +3 disk first for +3 titles; TRD > SCL first for Pentagon titles;
3. origin: original release > unknown > re-release > other;
4. release order (the original release first), then ZXDB order.

Examples from the fixtures: Horace Goes to the Tower → the original TZX (not
the TAP); Where Time Stood Still (128K, also DSK, "fixed" DSK, MDR and
re-releases) → `WhereTimeStoodStill.tzx.zip`; Chase H.Q. → `ChaseH.Q..tzx.zip`
(not `_2`), without TZX the `128` TAP for the 128K and the `48` TAP for a
48K; Acheton (+3) → `Acheton(SideA).dsk.zip`.

`instructions`: English (or unspecified language) first, then TXT > HTML >
PDF > RTF/DOC > others > scans. `pokes`: the `.pok` additional download.

## Distribution rule

`download` refuses (`LibError::NotDistributable { reason, web_page }`) unless
all of this holds:

* the entry's ZXDB availability is "Available" (checked on the `Entry`
  passed in *and* on its ZXDB record from `details`, so an edited `Entry`
  does not get through). Every other value is refused with its reason:
  "Distribution denied by the copyright holder", "Distribution denied: the
  copyright holder still sells this title", "Never released...", "Missing in
  action...", "Not archived by ZXDB: the title is available elsewhere",
  duplicates and unknown/missing values;
* the file is one of the record's files (game files or additional
  downloads; otherwise `NotFound`);
* it lives on the ZXDB mirrors: paths under `/pub/` and `/zxdb/` (never
  `/denied/`, never other sites), fetched from https://spectrumcomputing.co.uk,
  https://worldofspectrum.net (`/pub/` only) or https://zxinfo.dk/media, in
  that order. Redirects are followed only between these hosts.

This applies to cached copies too. The web page (`web_page`) is the place to
send the user instead. Details, settings and screens can be shown for every
entry (screens come from the same mirrors, `/zxscreens/...` from
zxinfo.dk/media).

## Data source and attribution

* **ZXDB** — the ZX Spectrum database (https://github.com/zxdb/ZXDB),
  maintained by Einar Saukas and contributors. All titles, credits,
  availability, file lists and the files themselves are ZXDB's.
* **ZXInfo API** (https://api.zxinfo.dk/v3, by Thomas Heckmann;
  documentation in `public/swagger_v3.yaml` of
  https://github.com/thomasheckmann/zxinfo-api-v3) serves ZXDB as JSON. Used:
  `/search` (text; `machinetype`, `genretype`, `year`, `availability`,
  `contenttype` filters; `sort` title/date/relevance; `size`/`offset` paging;
  `offset=random`), `/games/{id}?mode=full`. Not used (yet): `/suggest`
  (type-ahead), `/metadata` (filter values), `/games/morelikethis/{id}`,
  `/filecheck/{md5}` (identify a local file), `/authors`, `/publishers`,
  `/magazines`.
* **Spectrum Computing** (https://spectrumcomputing.co.uk), **World of
  Spectrum Classic** (https://worldofspectrum.net) and **ZXInfo**
  (https://zxinfo.dk/media) host the files. The entry pages linked from the
  UI are Spectrum Computing's.

The frontend should credit "Data: ZXDB via ZXInfo; files: Spectrum
Computing / World of Spectrum / ZXInfo" where the library is shown.

Being a good citizen: requests carry `User-Agent: Ferrite/0.1 (ZX Spectrum
emulator)` (no personal data; the ZXInfo documentation also asks client
authors to tell them about their client, which is up to the Ferrite
maintainers), go out one at a time per host with at least 250 ms between
them (`set_min_interval` adds a pause between any two requests, whatever the
host, for batch jobs), use small pages (`mode=tiny`, 20 hits by default, at most 50), time out
(10 s connect, 30 s API, 120 s files), retry a 429/502/503/504 once after
its `Retry-After` (at most 5 s; longer ones are returned as
`Http { status, retry_after }`) or 2 s, and everything is cached.

## Cache

`Library::new(cache_dir)`; the frontend passes the platform cache directory.

```text
<cache_dir>/
  api/games/<id>.json      full records, fresh for 7 days
  api/search/<hash>.json   search pages, fresh for 1 day (hash: FNV-1a of the URL)
  files/<mirror path>      downloads and screens, kept for good, e.g.
                           files/pub/sinclair/games/h/HoraceGoesToTheTower.tzx.zip
```

A second `details`, `search`, `screen` or `download` of the same thing is
served from disk without network access (`Download::from_cache`,
`Library::requests_made`). When the network fails, stale API responses are
used; `set_offline(true)` uses the cache only. Files are written to a
temporary name and renamed, path components are made safe for Windows. The
whole directory may be deleted at any time.

## Tests

```sh
export CARGO_TARGET_DIR=$PWD/target/agent-library   # optional
cargo test -p zx-library                            # offline: fixtures + a local HTTP stand-in
cargo test -p zx-library --test online -- --ignored --test-threads=1 --nocapture
```

* `tests/offline.rs`: parsing, `best_file`, settings, the refusal rule
  (denied, other availabilities, tampered entries, foreign files, files off
  the mirrors), cache behaviour, all without network (`set_offline`).
* `tests/http.rs`: the HTTP path against a local server: URL and
  User-Agent, caching, 404/500/bad JSON, Retry-After, redirects, spacing of
  requests, the random fallback.
* `tests/online.rs` (ignored): real search with filters and paging, random,
  Horace Goes to the Tower (details twice, screens, download twice, its
  POKEs, then loaded into `zx::Machine`: its loading screen appears, the tape
  runs to its end, the game runs from RAM), Knight Lore refused, Where Time
  Stood Still (128K, SpeedLock) and Acheton (+3 disk) loaded.
* `tests/fixtures/`: real responses recorded on 2026-11-03 (`/v3/games/<id>?mode=full`
  for Horace Goes to the Tower, Where Time Stood Still, Acheton, Knight Lore,
  Spectrum Computing Has Got Love Bugs (Kempston mouse), Chase H.Q., Horace
  & the Spiders, Benny Hill's Madcap Chase (48K + AY); a `/v3/search` page).
  Bulky fields the crate does not read (magazine references, hashes, TOSEC
  paths, links, compilations, series...) were removed to keep them small.

## Known gaps

* The API cannot sort by score: `Sort::Score` orders each page (fetched by
  relevance) by score. `Sort::Title` is the server's byte order
  ("Horace Miner" before "Horace and ...").
* The API's random mode answered 502 on 2026-11-03 (shortly before the
  whole API went 502 for over 45 minutes, so it may have been the outage
  starting). On a 5xx `random` falls back to a random page of the ordinary
  search for the rest of the `Library`'s life.
* No "popular" list: the API has none.
* Year ranges are sent as a list of years (the API takes exact years).
* Results stop at 10 000 (Elasticsearch window); later pages are refused.
* TR-DOS images (most Pentagon titles) need the Beta Disk support that is
  not in `zx::Machine::load_file` yet.
* Files of non-"Available" entries are refused even when they are only
  documents (instructions, POKEs).
