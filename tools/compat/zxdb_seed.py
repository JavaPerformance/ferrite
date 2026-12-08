#!/usr/bin/env python3
"""Fallback for the compatibility sweep when the ZXInfo API is down.

Reads the ZXDB MySQL dump (https://github.com/zxdb/ZXDB, ZXDB_mysql.sql.zip,
downloaded once into /root/thingy/third_party/compat/zxdb/), converts the
tables the sweep needs to SQLite, picks the same candidate pools that
`ferrite-compat select` takes from API searches, and writes their records
into the sweep's PRIVATE zx-library cache (/root/thingy/third_party/compat/cache,
never the desktop app's cache) in the shape of the API's
/v3/games/<id>?mode=full answers, so that zx-library's own `details` and
`download` (distribution rule, mirror allow-list, pacing) work unchanged.

Seeded records carry "_seededFrom": "ZXDB dump <version>" and a sibling
"<id>.json.seeded" marker file. Delete them to go back to API records.

    python3 -I zxdb_seed.py            # convert (once), pick pools, seed
"""

import json
import os
import re
import sqlite3
import sys
import zipfile

ROOT = "/root/thingy/third_party/compat"
ZXDB = os.path.join(ROOT, "zxdb")
DUMP_ZIP = os.path.join(ZXDB, "ZXDB_mysql.sql.zip")
DB = os.path.join(ZXDB, "zxdb.sqlite")
CACHE = os.path.join(ROOT, "cache")
VERSION = "1.0.243 (2026-10-26)"

TABLES = {
    "entries", "downloads", "availabletypes", "machinetypes", "filetypes", "schemetypes",
    "sourcetypes", "extensions", "genretypes", "scores", "releases", "publishers", "labels",
    "tags", "members", "relations", "notes",
}


def parse_values(s, i):
    """Parse '(a, 'b', NULL), (...)' starting at s[i]; yields tuples."""
    n = len(s)
    while i < n:
        while i < n and s[i] in " \t\r\n,":
            i += 1
        if i >= n or s[i] == ";":
            return
        assert s[i] == "(", s[i:i + 40]
        i += 1
        row = []
        while True:
            while s[i] == " ":
                i += 1
            c = s[i]
            if c == "'":
                i += 1
                buf = []
                while True:
                    c = s[i]
                    if c == "\\":
                        nx = s[i + 1]
                        buf.append({"n": "\n", "r": "\r", "t": "\t", "0": "\0"}.get(nx, nx))
                        i += 2
                    elif c == "'":
                        if s[i + 1] == "'":
                            buf.append("'")
                            i += 2
                        else:
                            i += 1
                            break
                    else:
                        buf.append(c)
                        i += 1
                row.append("".join(buf))
            else:
                j = i
                while s[j] not in ",)":
                    j += 1
                tok = s[i:j].strip()
                i = j
                if tok == "NULL":
                    row.append(None)
                else:
                    try:
                        row.append(int(tok))
                    except ValueError:
                        row.append(float(tok))
            while s[i] == " ":
                i += 1
            if s[i] == ",":
                i += 1
                continue
            assert s[i] == ")"
            i += 1
            break
        yield tuple(row)


def convert():
    if os.path.exists(DB):
        return
    sql = zipfile.ZipFile(DUMP_ZIP).read("ZXDB_mysql.sql").decode("utf8")
    db = sqlite3.connect(DB + ".tmp")
    cols = {}
    for m in re.finditer(r"CREATE TABLE IF NOT EXISTS `(\w+)` \((.*?)\r?\n\) ENGINE", sql, re.S):
        name = m.group(1)
        if name in TABLES:
            cols[name] = re.findall(r"^\s+`(\w+)`", m.group(2), re.M)
            db.execute(f"CREATE TABLE {name} ({', '.join(cols[name])})")
    for m in re.finditer(r"INSERT INTO `(\w+)` \(([^)]*)\) VALUES\r?\n", sql):
        name = m.group(1)
        if name not in TABLES:
            continue
        names = re.findall(r"`(\w+)`", m.group(2))
        q = f"INSERT INTO {name} ({', '.join(names)}) VALUES ({', '.join('?' * len(names))})"
        db.executemany(q, parse_values(sql, m.end()))
    for idx in ["downloads(entry_id)", "releases(entry_id)", "publishers(entry_id)", "members(entry_id)",
                "relations(entry_id)", "notes(entry_id)", "scores(entry_id)"]:
        t, c = idx.split("(")
        db.execute(f"CREATE INDEX ix_{t}_{c[:-1]} ON {idx}")
    db.commit()
    db.close()
    os.rename(DB + ".tmp", DB)


PROGRAM_EXT = (".tzx.zip", ".tap.zip", ".pzx.zip", ".csw.zip", ".wav.zip", ".z80.zip", ".sna.zip",
               ".szx.zip", ".slt.zip", ".dsk.zip", ".trd.zip", ".scl.zip", ".fdi.zip", ".rom.zip",
               ".mdr.zip", ".dck.zip")
GAME_GENRES = ("Adventure Game", "Arcade Game", "Casual Game", "Game", "Puzzle Game", "Sport Game",
               "Strategy Game")
SPECTRUM = ("ZX-Spectrum", "Pentagon", "Scorpion", "Timex TC2048")


class Zxdb:
    def __init__(self):
        self.db = sqlite3.connect(DB)
        q = self.db.execute
        self.ext = sorted(q("SELECT ext, text FROM extensions").fetchall(), key=lambda r: -len(r[0]))
        self.lk = {}
        for t in ["availabletypes", "machinetypes", "filetypes", "schemetypes", "sourcetypes", "genretypes"]:
            self.lk[t] = dict(q(f"SELECT id, text FROM {t}").fetchall())
        self.labels = dict(q("SELECT id, name FROM labels").fetchall())

    def fmt(self, link):
        low = link.lower()
        for e, t in self.ext:
            if low.endswith(e.lower()):
                return t
        return ""

    def record(self, eid):
        q = self.db.execute
        e = q("SELECT id, title, machinetype_id, genretype_id, availabletype_id, max_players, language_id "
              "FROM entries WHERE id = ?", (eid,)).fetchone()
        if e is None:
            return None
        _, title, mt, gt, av, players, lang = e
        genre = self.lk["genretypes"].get(gt)
        rels = q("SELECT release_seq, release_year FROM releases WHERE entry_id = ? ORDER BY release_seq",
                 (eid,)).fetchall()
        year = next((y for s, y in rels if s == 0), None)
        sc = q("SELECT score, votes FROM scores WHERE entry_id = ?", (eid,)).fetchone()
        pubs = q("SELECT release_seq, label_id FROM publishers WHERE entry_id = ? ORDER BY release_seq, publisher_seq",
                 (eid,)).fetchall()
        tags = q("SELECT t.name, t.tagtype_id FROM members m JOIN tags t ON t.id = m.tag_id WHERE m.entry_id = ?",
                 (eid,)).fetchall()
        hw = q("SELECT e.title FROM relations r JOIN entries e ON e.id = r.original_id "
               "WHERE r.entry_id = ? AND r.relationtype_id = 'h'", (eid,)).fetchall()
        notes = q("SELECT notetype_id, text FROM notes WHERE entry_id = ?", (eid,)).fetchall()
        dls = q("SELECT release_seq, file_link, file_size, filetype_id, schemetype_id, sourcetype_id, comments, "
                "language_id, machinetype_id FROM downloads WHERE entry_id = ? ORDER BY id", (eid,)).fetchall()
        releases = []
        additional = []
        by_seq = {}
        for seq, y in rels:
            r = {"releaseSeq": seq, "yearOfRelease": y, "files": [],
                 "publishers": [{"name": self.labels.get(l)} for s, l in pubs if s == seq]}
            releases.append(r)
            by_seq[seq] = r
        for seq, link, size, ft, scheme, source, comments, dlang, dmt in dls:
            f = {"path": link, "size": size, "type": self.lk["filetypes"].get(ft, ""), "format": self.fmt(link)}
            if link.lower().endswith(PROGRAM_EXT) and seq in by_seq:
                f["origin"] = self.lk["sourcetypes"].get(source)
                f["comments"] = comments
                f["encodingScheme"] = self.lk["schemetypes"].get(scheme) if scheme else None
                by_seq[seq]["files"].append(f)
            else:
                f["language"] = dlang
                additional.append(f)
        src = {
            "contentType": "SOFTWARE",
            "title": title,
            "originalYearOfRelease": year,
            "machineType": self.lk["machinetypes"].get(mt),
            "numberOfPlayers": players,
            "genre": genre,
            "genreType": genre.split(":")[0] if genre else None,
            "genreSubType": genre.split(": ", 1)[1] if genre and ": " in genre else None,
            "language": lang,
            "availability": self.lk["availabletypes"].get(av),
            "score": {"score": float(sc[0]), "votes": sc[1]} if sc else None,
            "controls": [{"control": n} for n, t in tags if t == "J"],
            "features": [{"name": n} for n, t in tags if t == "F"],
            "requiresHardware": [{"title": t} for (t,) in hw],
            "remarks": "\n".join(t for k, t in notes if k == "R") or None,
            "knownErrors": "\n".join(t for k, t in notes if k == "E") or None,
            "publishers": [{"name": self.labels.get(l)} for s, l in pubs if s == 0],
            "releases": releases,
            "additionalDownloads": additional,
            "screens": [],
        }
        return {"_id": f"{eid:07d}", "found": True, "_seededFrom": f"ZXDB dump {VERSION}", "_source": src}


def main():
    convert()
    z = Zxdb()
    q = z.db.execute
    base = ("SELECT e.id, e.machinetype_id, e.genretype_id, r.release_year, COALESCE(s.votes, 0), "
            "COALESCE(s.score, 0) FROM entries e JOIN releases r ON r.entry_id = e.id AND r.release_seq = 0 "
            "LEFT JOIN scores s ON s.entry_id = e.id WHERE e.availabletype_id = 'A' AND EXISTS (SELECT 1 FROM "
            "downloads d WHERE d.entry_id = e.id AND (d.file_link LIKE '/pub/%' OR d.file_link LIKE '/zxdb/%') "
            "AND (" + " OR ".join(f"lower(d.file_link) LIKE '%{x}'" for x in PROGRAM_EXT[:13]) + "))")
    rows = q(base).fetchall()
    mts, gts = z.lk["machinetypes"], z.lk["genretypes"]
    info = {}
    for eid, mt, gt, year, votes, score in rows:
        info[eid] = (mts.get(mt) or "", gts.get(gt) or "", year, votes, float(score))

    def pick(name, pred, n):
        ids = [e for e, v in info.items() if pred(*v)]
        ids.sort(key=lambda e: (-info[e][3], -info[e][4], e))
        return [(e, name) for e in ids[:n]]

    is_game = lambda g: g.split(":")[0] in GAME_GENRES
    spectrum = lambda m: m.startswith(SPECTRUM[:3])
    pools = []
    for y in range(1982, 1993):
        pools += pick(f"year:{y}", lambda m, g, yy, v, s, y=y: yy == y and is_game(g) and spectrum(m), 45)
    pools += pick("homebrew", lambda m, g, yy, v, s: (yy or 0) >= 1993 and is_game(g) and spectrum(m), 70)
    m128 = ("ZX-Spectrum 128K", "ZX-Spectrum 48K/128K", "ZX-Spectrum 128 +2", "ZX-Spectrum 128K (load in USR0 mode)")
    pools += pick("128k", lambda m, g, yy, v, s: m in m128 and is_game(g), 60)
    p3 = ("ZX-Spectrum 128 +3", "ZX-Spectrum 128 +2A/+3", "ZX-Spectrum 128 +2B")
    pools += pick("plus3", lambda m, g, yy, v, s: m in p3 and is_game(g), 30)
    pent = ("Pentagon 128", "Scorpion")
    pools += pick("pentagon", lambda m, g, yy, v, s: m in pent and is_game(g), 30)
    pools += pick("pentagon-demo", lambda m, g, yy, v, s: m in pent and g.startswith("Demoscene"), 25)
    pools += pick("demo128", lambda m, g, yy, v, s: m in m128 and g.startswith("Demoscene"), 15)
    pools += pick("timex", lambda m, g, yy, v, s: m.startswith("Timex TC2048"), 10)
    # Protected / turbo loaders: titles with a program file in that scheme.
    for sid, text in z.lk["schemetypes"].items():
        if text in ("None", "Undetermined") or text.startswith("ZX81"):
            continue
        ids = [e for (e,) in q("SELECT DISTINCT entry_id FROM downloads WHERE schemetype_id = ?", (sid,)).fetchall()
               if e in info]
        ids.sort(key=lambda e: (-info[e][3], -info[e][4], e))
        pools += [(e, f"scheme:{text}") for e in ids[:8]]
    # Disk and snapshot releases.
    for ext, name in [(".dsk.zip", "dsk"), (".trd.zip", "trdos"), (".scl.zip", "trdos"), (".z80.zip", "snapshot"),
                      (".sna.zip", "snapshot"), (".szx.zip", "snapshot")]:
        ids = [e for (e,) in q("SELECT DISTINCT entry_id FROM downloads WHERE lower(file_link) LIKE ?",
                                (f"%{ext}",)).fetchall() if e in info]
        ids.sort(key=lambda e: (-info[e][3], -info[e][4], e))
        pools += [(e, name) for e in ids[:25]]
    # Multi-load titles (remarks).
    ids = [e for (e,) in q("SELECT DISTINCT entry_id FROM notes WHERE lower(text) LIKE '%multi%load%'").fetchall()
           if e in info]
    ids.sort(key=lambda e: (-info[e][3], -info[e][4], e))
    pools += [(e, "multiload") for e in ids[:20]]

    games = os.path.join(CACHE, "api", "games")
    os.makedirs(games, exist_ok=True)
    seeded = 0
    out = ["id\tpool\tvotes\tscore\tyear\tmachine"]
    for eid, pool in pools:
        mt, g, y, v, s = info[eid]
        out.append(f"{eid:07d}\t{pool}\t{v}\t{s}\t{y or ''}\t{mt}")
        path = os.path.join(games, f"{eid:07d}.json")
        if os.path.exists(path) and not os.path.exists(path + ".seeded"):
            continue  # a real API record: keep it
        with open(path + ".tmp", "w") as f:
            json.dump(z.record(eid), f)
        os.replace(path + ".tmp", path)
        with open(path + ".seeded", "w") as f:
            f.write(f"seeded from the ZXDB dump {VERSION}, not from the ZXInfo API\n")
        seeded += 1
    with open(os.path.join(ROOT, "pool.tsv"), "w") as f:
        f.write("\n".join(out) + "\n")
    print(f"{len(info)} available entries with program files; {len(pools)} pool rows "
          f"({len(set(e for e, _ in pools))} titles), {seeded} records seeded", file=sys.stderr)


if __name__ == "__main__":
    main()
