//! The release's web page (U2): a folder `web/` with `index.html`, the
//! picture and copies of the release's files, that works opened from the
//! disk (`file://`) and uses nothing from elsewhere: no fonts, scripts,
//! styles or pictures from other sites, no trackers.
//!
//! Playable (U4.1 D15): with the web port built (`ports/web/build.sh`), the
//! `#play` section embeds a copy of it in `web/play/` that plays the
//! release's tape on its machine, started by a click (browsers start sound
//! only after one). No network: the port's CSP (`connect-src 'self'`)
//! stays, and the tape comes from the folder's `files/`. Opened from the
//! disk, a browser that refuses WebAssembly from files gets told to run a
//! local web server. Ferrite never puts the page online: that is the
//! author's choice.

use std::path::{Path, PathBuf};

use super::Info;

/// The web port to embed: its built `dist/` folder and the game's entry
/// point (the page's test waits for it).
#[derive(Clone, Debug)]
pub struct Play {
    pub dist: PathBuf,
    pub entry: Option<u16>,
}

/// The built web port: `FERRITE_WEB_PORT` (a `dist/` folder), else
/// `web-port/` next to the program or in `../share/ferrite/`, else this
/// source tree's `ports/web/dist`. None when it is not built.
pub fn find_port() -> Option<PathBuf> {
    let mut tries: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("FERRITE_WEB_PORT") {
        tries.push(PathBuf::from(p));
    }
    if let Some(exe) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        tries.push(exe.join("web-port"));
        tries.push(exe.join("../share/ferrite/web-port"));
        tries.push(exe.join("../Resources/web-port"));
    }
    tries.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ports/web/dist"));
    tries.into_iter().find(|d| is_port(d))
}

fn is_port(d: &Path) -> bool {
    d.join("index.html").is_file() && d.join("pkg/ferrite_web_bg.wasm").is_file() && d.join("js/release.js").is_file()
}

/// The folder's files: (path inside `web/`, contents). With `play`, the
/// web port's files under `play/` too (an error when it cannot be read).
pub fn make(
    info: &Info,
    files: &[(String, Vec<u8>)],
    picture_png: Option<Vec<u8>>,
    play: Option<&Play>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    if let Some(png) = picture_png {
        out.push(("picture.png".to_string(), png));
    }
    for (name, data) in files {
        out.push((format!("files/{name}"), data.clone()));
    }
    let tape = files.iter().find(|f| f.0.ends_with(".tap")).map(|f| f.0.as_str());
    let playable = match (play, tape) {
        (Some(p), Some(tap)) => {
            out.extend(play_files(info, p, tap)?);
            true
        }
        _ => false,
    };
    out.insert(0, ("index.html".to_string(), page(info, files, playable).into_bytes()));
    Ok(out)
}

/// The web port's files for `play/`: all of `dist/` but the demo game, the
/// service worker and the app manifest (this is the release's page, not the
/// installable app), with the release's game named in its `index.html`.
fn play_files(info: &Info, p: &Play, tap: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut stack = vec![p.dist.clone()];
    while let Some(d) = stack.pop() {
        let rd = std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        for e in rd.flatten() {
            let path = e.path();
            let rel = path.strip_prefix(&p.dist).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                if rel != "games" {
                    stack.push(path);
                }
                continue;
            }
            if matches!(rel.as_str(), "sw.js" | "manifest.webmanifest") {
                continue;
            }
            let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let data = if rel == "index.html" { play_index(info, &String::from_utf8_lossy(&data), tap, p.entry)?.into_bytes() } else { data };
            out.push((format!("play/{rel}"), data));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// The web port's `index.html` for the release: the game in a
/// `<meta name="ferrite-release">` (read by the port's `js/release.js`),
/// its title, and no app manifest.
pub fn play_index(info: &Info, html: &str, tap: &str, entry: Option<u16>) -> Result<String, String> {
    if !html.contains("connect-src 'self'") {
        return Err("the web port's index.html has no Content-Security-Policy with connect-src 'self'".into());
    }
    let mut json = format!(
        "{{\"title\":{},\"tape\":{},\"model\":{}",
        json_str(&info.title),
        json_str(&href(&format!("../files/{tap}"))),
        json_str(info.model_id)
    );
    if let Some(e) = entry {
        json.push_str(&format!(",\"entry\":{e}"));
    }
    json.push('}');
    let meta = format!("<meta name=\"ferrite-release\" content=\"{}\">\n", esc(&json));
    let mut h = String::with_capacity(html.len() + meta.len());
    for line in html.split_inclusive('\n') {
        if line.contains("rel=\"manifest\"") {
            continue;
        }
        if line.trim_start().starts_with("<title>") {
            h.push_str(&format!("<title>{}: play</title>\n", esc(&info.title)));
            continue;
        }
        h.push_str(line);
        if line.trim_start().starts_with("<meta charset") {
            h.push_str(&meta);
        }
    }
    if !h.contains("name=\"ferrite-release\"") {
        return Err("the web port's index.html has no <meta charset> line".into());
    }
    Ok(h)
}

/// A JSON string.
fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// HTML-escaped text.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

/// A link's path, each part percent-encoded where needed.
fn href(path: &str) -> String {
    let mut o = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// The Spectrum's border colours, for the frame around the picture.
const BORDER: [&str; 8] = ["#000000", "#0000d7", "#d70000", "#d700d7", "#00d700", "#00d7d7", "#d7d700", "#d7d7d7"];

fn page(info: &Info, files: &[(String, Vec<u8>)], playable: bool) -> String {
    let title = esc(&info.title);
    let mut h = String::new();
    h.push_str(&format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="generator" content="Ferrite {version}">
<title>{title}: a ZX Spectrum game</title>
<style>
/* Plain, in the Spectrum's colours; system fonts only. */
:root {{ color-scheme: dark; }}
body {{ margin: 0; background: #000; color: #d7d7d7; font: 1rem/1.5 "DejaVu Sans Mono", "Courier New", Courier, monospace; }}
.page {{ max-width: 44rem; margin: 0 auto; padding: 1rem; }}
a {{ color: #00ffff; }}
a:visited {{ color: #ff80ff; }}
a:focus-visible, .skip:focus {{ outline: 3px solid #ffff00; outline-offset: 2px; }}
.skip {{ position: absolute; left: -100rem; }}
.skip:focus {{ left: 1rem; top: 1rem; background: #000; padding: .25rem .5rem; }}
h1 {{ font-size: 2rem; line-height: 1.2; margin: 1rem 0 .25rem; color: #ffff00; letter-spacing: .05em; }}
h2 {{ display: inline-block; font-size: 1.1rem; margin: 1.75rem 0 .5rem; padding: 0 .5rem; background: #d7d7d7; color: #000; }}
.by {{ margin: 0 0 1rem; color: #00ffff; }}
figure {{ margin: 0; }}
figure img {{ display: block; width: 100%; max-width: 512px; height: auto; image-rendering: pixelated; border: 16px solid {border}; outline: 1px solid #5f5f5f; }}
figcaption {{ font-size: .875rem; color: #b8b8b8; }}
table {{ border-collapse: collapse; }}
th, td {{ text-align: left; vertical-align: top; padding: .15rem 1rem .15rem 0; }}
th {{ color: #ffff00; font-weight: normal; }}
.play {{ border: 2px dashed #d7d7d7; padding: .5rem 1rem; }}
.play iframe {{ display: block; width: 100%; aspect-ratio: 4 / 3.4; border: 0; background: #14151b; }}
.note {{ font-size: .875rem; color: #b8b8b8; }}
footer {{ margin: 2.5rem 0 1rem; font-size: .875rem; color: #b8b8b8; }}
</style>
</head>
<body>
<a class="skip" href="#main">Skip to the game</a>
<div class="page">
<header>
<h1>{title}</h1>
"##,
        version = env!("CARGO_PKG_VERSION"),
        border = BORDER[(info.border & 7) as usize],
    ));
    if let Some(by) = info.by() {
        h.push_str(&format!("<p class=\"by\">{}</p>\n", esc(&by)));
    }
    h.push_str("</header>\n<main id=\"main\">\n");
    if info.picture.is_some() {
        h.push_str(&format!(
            "<figure>\n<img src=\"picture.png\" width=\"512\" height=\"384\" alt=\"{}\">\n<figcaption>{}</figcaption>\n</figure>\n",
            esc(&info.alt_text()),
            esc(&info.picture_caption())
        ));
    }
    let tap = files.iter().find(|f| f.0.ends_with(".tap")).map(|f| f.0.as_str()).unwrap_or("");
    // The section names the tape and the machine as data- attributes; with
    // the web port (play/), it holds the game itself.
    h.push_str(&format!(
        "<section id=\"play\" class=\"play\" aria-labelledby=\"play-h\" data-ferrite-play=\"1\" data-tape=\"{}\" data-model=\"{}\">\n\
         <h2 id=\"play-h\">Play</h2>\n",
        esc(&href(&format!("files/{tap}"))),
        esc(info.model_id)
    ));
    if playable {
        h.push_str(&format!(
            "<p>Click <strong>Play</strong> on the screen to start the game, with sound; then use the keys below. \
             It runs here in the browser, on the {machine}, and sends nothing anywhere.</p>\n\
             <iframe src=\"play/index.html\" title=\"{title} in the Ferrite emulator\" allow=\"fullscreen; gamepad\" allowfullscreen></iframe>\n\
             <p class=\"note\"><a href=\"play/index.html\">Open the game on a page of its own</a> (bigger; full screen; \
             the menu has the machine, the tape and the keyboard). Some browsers will not run it from a file on the disk: \
             it then says so. Start a small local web server in this folder instead, for example \
             <code>python3 -m http.server --bind 127.0.0.1 8000</code>, and open <code>127.0.0.1:8000</code>.</p>\n",
            machine = esc(zx::Model::from_id(info.model_id).map_or(info.model_id, |m| m.name())),
            title = esc(&info.title),
        ));
    } else {
        h.push_str(
            "<p>Download the tape below and load it in an emulator or on a Spectrum. \
             (A release made with Ferrite's web port built plays here in the browser.)</p>\n",
        );
    }
    h.push_str("</section>\n");
    h.push_str("<section aria-labelledby=\"about-h\">\n<h2 id=\"about-h\">About</h2>\n");
    h.push_str(&format!("<p>{}</p>\n</section>\n", esc(&info.blurb())));
    if !info.controls.is_empty() {
        h.push_str("<section aria-labelledby=\"controls-h\">\n<h2 id=\"controls-h\">Controls</h2>\n<table>\n");
        for (k, v) in &info.controls {
            h.push_str(&format!("<tr><th scope=\"row\">{}</th><td>{}</td></tr>\n", esc(k), esc(v)));
        }
        h.push_str("</table>\n</section>\n");
    }
    h.push_str("<section aria-labelledby=\"machines-h\">\n<h2 id=\"machines-h\">Machines</h2>\n<ul>\n");
    for (i, m) in info.machines.iter().enumerate() {
        let best = if info.best.as_deref() == Some(m.as_str()) { " (best)" } else { "" };
        let _ = i;
        h.push_str(&format!("<li>{}{best}</li>\n", esc(m)));
    }
    h.push_str("</ul>\n");
    if !info.uses.is_empty() {
        h.push_str(&format!("<p>Uses: {}.</p>\n", esc(&info.uses.join("; "))));
    }
    h.push_str("</section>\n");
    h.push_str("<section aria-labelledby=\"download-h\">\n<h2 id=\"download-h\">Download</h2>\n<ul>\n");
    for (name, data) in files {
        let what = info.files.iter().find(|f| &f.name == name).map(|f| f.what.as_str()).unwrap_or("");
        h.push_str(&format!(
            "<li><a href=\"{}\" download>{}</a> ({}): {}</li>\n",
            esc(&href(&format!("files/{name}"))),
            esc(name),
            esc(&crate::ui::fmt::size(data.len() as u64)),
            esc(what)
        ));
    }
    h.push_str("</ul>\n</section>\n");
    h.push_str("<section aria-labelledby=\"load-h\">\n<h2 id=\"load-h\">How to load</h2>\n");
    h.push_str(
        "<p><strong>In an emulator</strong> (Ferrite, Fuse, ZEsarUX, Spectaculator, ...): open the <code>.tzx</code> \
         or the <code>.tap</code>; most start the tape by themselves.</p>\n<ul>\n",
    );
    for (k, v) in &info.loading {
        h.push_str(&format!("<li><strong>{}:</strong> {}</li>\n", esc(k), esc(v)));
    }
    h.push_str("</ul>\n</section>\n</main>\n");
    h.push_str(&format!(
        "<footer>\n<p>Released {} with Ferrite {}. This page works offline and uses nothing from other sites.</p>\n</footer>\n</div>\n</body>\n</html>\n",
        esc(&info.date),
        env!("CARGO_PKG_VERSION")
    ));
    h
}

/// The page's problems: links and pictures that are not files of the
/// folder, and anything from elsewhere (`http:`, `https:`, `//...`,
/// `url(...)` and `@import` in styles). With the playable copy of the web
/// port (`play/`): the same for its page, its Content-Security-Policy
/// (`default-src` and `connect-src` only `'self'`), its tape, and no
/// `http:`/`https:` in any of its files (but the SVG and XHTML namespace
/// names, which are not fetched). Empty: fine. Also the count of local
/// references checked.
pub fn problems(dir: &std::path::Path) -> (Vec<String>, usize) {
    let mut bad = Vec::new();
    let html = match std::fs::read_to_string(dir.join("index.html")) {
        Ok(h) => h,
        Err(e) => return (vec![format!("index.html: {e}")], 0),
    };
    let lower = html.to_ascii_lowercase();
    for pat in ["http:", "https:", "url(", "@import", "<script", "<link", "<object", "<embed", "srcdoc"] {
        if lower.contains(pat) {
            bad.push(format!("contains {pat}"));
        }
    }
    let mut n = links(dir, "", &html, &["href=\"", "src=\"", "data-tape=\""], &mut bad);
    if lower.contains("<iframe") {
        // Only the playable copy of the web port, in this folder.
        let frames = lower.matches("<iframe").count();
        if frames != lower.matches("<iframe src=\"play/index.html\"").count() {
            bad.push("an <iframe> that is not play/index.html".into());
        }
        if dir.join("play/index.html").is_file() {
            n += play_problems(dir, &mut bad);
        }
    }
    (bad, n)
}

/// The `play/` folder's problems (see [`problems`]); the count checked.
fn play_problems(dir: &Path, bad: &mut Vec<String>) -> usize {
    let play = dir.join("play");
    let html = std::fs::read_to_string(play.join("index.html")).unwrap_or_default();
    let mut n = links(&play, "play/", &html, &["href=\"", "src=\""], bad);
    match html.find("http-equiv=\"Content-Security-Policy\"").and_then(|i| html[i..].find("content=\"").map(|j| i + j + 9)) {
        None => bad.push("play/index.html: no Content-Security-Policy".into()),
        Some(i) => {
            let csp = &html[i..i + html[i..].find('"').unwrap_or(0)];
            for want in ["default-src 'self'", "connect-src 'self'"] {
                let d = want.split(' ').next().unwrap_or("");
                let has = csp.split(';').map(str::trim).find(|x| x.starts_with(&format!("{d} ")));
                if has != Some(want) {
                    bad.push(format!("play/index.html: the Content-Security-Policy's {d} is {has:?}, not \"{want}\""));
                }
            }
        }
    }
    // The game's tape, as the port reads it (js/release.js).
    let tape = html.find("name=\"ferrite-release\"").and_then(|i| {
        let m = &html[i..];
        let j = m.find("&quot;tape&quot;:&quot;")? + 23;
        Some(m[j..j + m[j..].find("&quot;")?].to_string())
    });
    match tape {
        None => bad.push("play/index.html: no ferrite-release game".into()),
        Some(t) => match t.strip_prefix("../files/") {
            Some(f) if !f.contains("..") && !f.contains(':') && dir.join("files").join(unpercent(f)).is_file() => n += 1,
            _ => bad.push(format!("play/index.html: its tape {t} is not a file of files/")),
        },
    }
    // Nothing from elsewhere in any of its files.
    let mut stack = vec![play.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
            if !matches!(ext, "html" | "js" | "mjs" | "css" | "json" | "webmanifest") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default().to_ascii_lowercase();
            let text = ["http://www.w3.org/2000/svg", "http://www.w3.org/1999/xlink", "http://www.w3.org/1999/xhtml"]
                .iter()
                .fold(text, |t, ns| t.replace(ns, ""));
            let rel = path.strip_prefix(dir).unwrap_or(&path).display().to_string();
            for pat in ["http:", "https:", "@import"] {
                if text.contains(pat) {
                    bad.push(format!("{rel} contains {pat}"));
                }
            }
            n += 1;
        }
    }
    n
}

/// Checks the page's `attrs` links resolve to files of `dir` (`#id`: a part
/// of the page); `shown` prefixes the paths in the messages. The count of
/// files checked.
fn links(dir: &Path, shown: &str, html: &str, attrs: &[&str], bad: &mut Vec<String>) -> usize {
    let mut n = 0;
    for attr in attrs {
        let mut rest = html;
        while let Some(i) = rest.find(attr) {
            rest = &rest[i + attr.len()..];
            let end = rest.find('"').unwrap_or(rest.len());
            let target = rest[..end].replace("&amp;", "&");
            rest = &rest[end..];
            if let Some(id) = target.strip_prefix('#') {
                if !html.contains(&format!("id=\"{id}\"")) {
                    bad.push(format!("{shown}{target}: no such part of the page"));
                }
                continue;
            }
            if target.starts_with("//") || target.contains(':') || target.contains("..") {
                bad.push(format!("{shown}{target}: not a file of the folder"));
                continue;
            }
            n += 1;
            if !dir.join(unpercent(&target)).is_file() {
                bad.push(format!("{shown}{target}: missing"));
            }
        }
    }
    n
}

fn unpercent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page's files and links resolve inside the folder, there is
    /// nothing from elsewhere, the text is escaped and the web port's hook
    /// is there.
    #[test]
    fn web_page_is_self_contained() {
        let mut info = Info::sample();
        info.title = "Rocks & <Stones>".into();
        let files = vec![("rocks.tap".to_string(), vec![1u8; 100]), ("rocks.tzx".to_string(), vec![2u8; 200])];
        let png = super::super::inlay::png_rgb(&vec![0u8; 256 * 192 * 3], 256, 192, None).unwrap();
        let out = make(&info, &files, Some(png), None).unwrap();
        let dir = std::env::temp_dir().join(format!("ferrite-web-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (p, d) in &out {
            let path = dir.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, d).unwrap();
        }
        let (bad, n) = problems(&dir);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(n, 4, "the picture, two downloads and the play hook's tape");
        let html = std::fs::read_to_string(dir.join("index.html")).unwrap();
        assert!(html.contains("<h1>Rocks &amp; &lt;Stones&gt;</h1>"));
        assert!(html.contains("alt=\"") && html.contains("lang=\"en\""));
        assert!(html.contains("id=\"play\"") && html.contains("data-tape=\"files/rocks.tap\""));
        assert!(!html.to_ascii_lowercase().contains("http"), "nothing from the network");
        // A broken page is caught: a missing file, a link elsewhere.
        std::fs::remove_file(dir.join("files/rocks.tzx")).unwrap();
        std::fs::write(dir.join("index.html"), html.replace("</main>", "<a href=\"https://example.com/x\">x</a></main>")).unwrap();
        let (bad, _) = problems(&dir);
        assert!(bad.iter().any(|b| b.contains("rocks.tzx: missing")), "{bad:?}");
        assert!(bad.iter().any(|b| b.contains("https:")), "{bad:?}");
        assert!(html.contains("Download the tape below") && !html.contains("<iframe"), "not playable without the web port");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn write_all(dir: &Path, files: &[(String, Vec<u8>)]) {
        let _ = std::fs::remove_dir_all(dir);
        for (p, d) in files {
            let path = dir.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, d).unwrap();
        }
    }

    fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            let (a, b) = (e.path(), to.join(e.file_name()));
            if a.is_dir() { copy_dir(&a, &b)? } else { std::fs::copy(&a, &b).map(|_| ())? }
        }
        Ok(())
    }

    /// A stand-in for the web port's dist/: what play_files reads.
    fn fake_port(dir: &Path) {
        let index = "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
            <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'\">\n\
            <title>Ferrite ZX Spectrum</title>\n<link rel=\"manifest\" href=\"manifest.webmanifest\">\n\
            <link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n<svg><use href=\"#i-play\"/></svg><symbol id=\"i-play\"></symbol>\n\
            <script src=\"js/guard.js\"></script>\n<script type=\"module\" src=\"js/app.js\"></script>\n</body>\n</html>\n";
        let files: Vec<(String, Vec<u8>)> = [
            ("index.html", index),
            ("style.css", "body{}"),
            ("js/app.js", "import './release.js'; const NS = 'http://www.w3.org/2000/svg';"),
            ("js/guard.js", "(function(){})();"),
            ("js/release.js", "export const x = 1;"),
            ("pkg/ferrite_web_bg.wasm", "\0asm"),
            ("sw.js", "// cache"),
            ("manifest.webmanifest", "{}"),
            ("games/demo.tzx", "ZXTape!"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.as_bytes().to_vec()))
        .collect();
        write_all(dir, &files);
    }

    /// With the web port: play/ holds it, without the demo game, the
    /// service worker and the app manifest; its page names the game; the
    /// release page frames it; the check passes and catches a script from
    /// elsewhere, a looser CSP and a missing tape.
    #[test]
    fn playable_page_embeds_the_web_port() {
        let base = std::env::temp_dir().join(format!("ferrite-web-play-{}", std::process::id()));
        let port = base.join("dist");
        fake_port(&port);
        assert!(is_port(&port));
        let mut info = Info::sample();
        info.title = "Rocks \"&\" Stones".into();
        info.picture = None;
        let files = vec![("rocks game.tap".to_string(), vec![1u8; 100]), ("rocks.tzx".to_string(), vec![2u8; 200])];
        let out = make(&info, &files, None, Some(&Play { dist: port.clone(), entry: Some(0x8000) })).unwrap();
        let names: Vec<&str> = out.iter().map(|f| f.0.as_str()).collect();
        for want in ["index.html", "play/index.html", "play/js/app.js", "play/js/guard.js", "play/pkg/ferrite_web_bg.wasm", "play/style.css"] {
            assert!(names.contains(&want), "{want} in {names:?}");
        }
        for not in ["play/sw.js", "play/manifest.webmanifest", "play/games/demo.tzx"] {
            assert!(!names.contains(&not), "{not} in {names:?}");
        }
        let web = base.join("web");
        write_all(&web, &out);
        let (bad, n) = problems(&web);
        assert!(bad.is_empty(), "{bad:?}");
        assert!(n >= 10, "{n}");
        let page = std::fs::read_to_string(web.join("index.html")).unwrap();
        assert!(page.contains("<iframe src=\"play/index.html\""), "{page}");
        assert!(page.contains("on the ZX Spectrum 48K") && page.contains("python3 -m http.server"));
        let pi = std::fs::read_to_string(web.join("play/index.html")).unwrap();
        assert!(
            pi.contains("<meta name=\"ferrite-release\" content=\"{&quot;title&quot;:&quot;Rocks \\&quot;&amp;\\&quot; Stones&quot;,&quot;tape&quot;:&quot;../files/rocks%20game.tap&quot;,&quot;model&quot;:&quot;48k&quot;,&quot;entry&quot;:32768}\">"),
            "{pi}"
        );
        assert!(pi.contains("<title>Rocks &quot;&amp;&quot; Stones: play</title>") && !pi.contains("rel=\"manifest\""), "{pi}");
        // Broken: a script from elsewhere, connect-src opened, the tape gone.
        std::fs::write(web.join("play/js/app.js"), "fetch('https://example.com/x')").unwrap();
        std::fs::write(web.join("play/index.html"), pi.replace("connect-src 'self'", "connect-src *")).unwrap();
        std::fs::remove_file(web.join("files/rocks game.tap")).unwrap();
        let (bad, _) = problems(&web);
        for want in ["play/js/app.js contains https:", "connect-src is Some(\"connect-src *\")", "its tape ../files/rocks%20game.tap", "files/rocks%20game.tap: missing"] {
            assert!(bad.iter().any(|b| b.contains(want)), "{want}: {bad:?}");
        }
        // A port without a CSP is refused outright.
        assert!(play_index(&info, "<meta charset=\"utf-8\">", "a.tap", None).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The acceptance of U4.1 D15: a release of a Minimal project with the
    /// real web port (ports/web/dist, built by its build.sh) loads in the
    /// Node harness (`ports/web/tests/release.test.mjs`): the page's own
    /// WebAssembly, its game as the app reads it, the tape on its model,
    /// to the game's entry point. Skipped, saying so, when the port is not
    /// built or Node is missing.
    #[test]
    fn playable_page_reaches_its_entry_in_node() {
        let Some(dist) = find_port() else {
            eprintln!("SKIPPED playable_page_reaches_its_entry_in_node: the web port is not built (ports/web/build.sh)");
            return;
        };
        if std::process::Command::new("node").arg("--version").output().is_err() {
            eprintln!("SKIPPED playable_page_reaches_its_entry_in_node: no node");
            return;
        }
        let dir = std::env::temp_dir().join(format!("ferrite-release-play-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::project::create(&dir, crate::project::Template::Minimal).unwrap();
        let p = crate::project::Project::open(&dir).unwrap();
        let o = super::super::Options {
            date: "2026-12-08".into(),
            trdos_rom: None,
            wav: zx_tape::WavOptions::default(),
            check: true,
            outputs: super::super::Outputs { web: true, play: true, ..super::super::Outputs::NONE },
            esxdos: None,
        };
        let r = super::super::release(&p, &o, &|_| {}).unwrap();
        assert_eq!(r.failed(), 0, "{:#?}", r.checks);
        let web = r.dir.join("web");
        assert!(web.join("play/index.html").is_file(), "{:?}", r.notes);
        let script = dist.join("../tests/release.test.mjs");
        let out = std::process::Command::new("node").arg(&script).arg(&web).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        eprintln!("{text}");
        assert!(out.status.success(), "{text}");
        assert!(text.contains("ok   the page's game reaches its entry point"), "{text}");
        // For the browser test and the screenshots (docs/studio/ux/u41/scripts/run-u41.sh).
        if let Some(keep) = std::env::var_os("FERRITE_PLAY_RELEASE_OUT") {
            let keep = PathBuf::from(keep);
            let _ = std::fs::remove_dir_all(&keep);
            copy_dir(&web, &keep).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
