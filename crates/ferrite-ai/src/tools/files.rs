//! Project file tools: list, read, write, patch (exact string replacement).
//! All paths go through `Workspace::resolve` (confined to the project).

use std::fmt::Write as _;
use std::path::Path;

use serde_json::json;

use super::{ApprovalKind, ApprovalRequest, Args, Effect, Tool, ToolOutput, object};
use crate::workspace::{RESERVED_DIR, Workspace};

/// Largest file write_file accepts.
const MAX_WRITE: usize = 1 << 20;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "list_files",
            "List the files in the project directory (or a subdirectory) with their sizes. Start here to see what a \
             project contains.",
            Effect::ReadOnly,
            object(
                json!({
                    "dir": {"type": "string", "description": "Project-relative directory. Default: the project root."},
                    "recursive": {"type": "boolean", "description": "Include subdirectories. Default true."}
                }),
                &[],
            ),
            list_files,
        ),
        Tool::new(
            "read_file",
            "Read a project text file with line numbers (for binary files: the size and the first bytes in hex). \
             Read only what you need: start_line with max_lines (or end_line) gives a range. A short file comes back \
             whole; a long one read without a range gives its first lines and an outline (labels or headings with \
             their line numbers) to choose the range from.",
            Effect::ReadOnly,
            object(
                json!({
                    "path": {"type": "string"},
                    "start_line": {"type": "integer", "minimum": 1, "description": "First line (1-based). Default 1."},
                    "max_lines": {"type": "integer", "minimum": 1, "maximum": 5000, "description": "Lines to return. Default: the whole file if it is short, else the first 100 (200 from a start_line)."},
                    "end_line": {"type": "integer", "minimum": 1, "description": "Last line to return (inclusive), instead of max_lines."}
                }),
                &["path"],
            ),
            read_file,
        ),
        Tool::new(
            "write_file",
            "Create or replace a text file in the project (parent directories are created). Use it for new files \
             (design doc, new source files); to change part of an existing file prefer patch_file.",
            Effect::Writes,
            object(
                json!({
                    "path": {"type": "string", "description": "Project-relative path."},
                    "content": {"type": "string", "description": "The complete file contents."}
                }),
                &["path", "content"],
            ),
            write_file,
        )
        .approval(|ws, a| {
            let after = a.str("content").map(|c| c.as_bytes().to_vec());
            write_approval_with(ws, "write_file", a.str("path").unwrap_or(""), after)
        }),
        Tool::new(
            "patch_file",
            "Edit a project text file by exact string replacement: `old` must occur exactly once (include enough \
             surrounding lines to make it unique) unless replace_all is true. Whitespace and case must match. For \
             several changes to one file, give `edits` instead of old/new: they apply in order, all or none, as one \
             change (one approval).",
            Effect::Writes,
            object(
                json!({
                    "path": {"type": "string"},
                    "old": {"type": "string", "description": "Exact text to replace (one edit)."},
                    "new": {"type": "string", "description": "Replacement text."},
                    "replace_all": {"type": "boolean", "description": "Replace every occurrence. Default false."},
                    "edits": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 50,
                        "description": "Several edits, applied in order (instead of old/new).",
                        "items": object(
                            json!({
                                "old": {"type": "string", "description": "Exact text to replace."},
                                "new": {"type": "string", "description": "Replacement text."},
                                "replace_all": {"type": "boolean", "description": "Default false."}
                            }),
                            &["old", "new"],
                        )
                    }
                }),
                &["path"],
            ),
            patch_file,
        )
        .approval(|ws, a| {
            // The patched text when the edits apply (else the tool fails
            // and the card has no diff to show).
            let after = apply_patch(ws, a).ok().map(|p| p.text.into_bytes());
            write_approval_with(ws, "patch_file", a.str("path").unwrap_or(""), after)
        }),
    ]
}

/// The approval request for writing `path` (create or overwrite).
pub(crate) fn write_approval(ws: &Workspace, tool: &str, path: &str) -> Vec<ApprovalRequest> {
    write_approval_with(ws, tool, path, None)
}

/// The same, with the new contents when known (the UI shows a diff).
pub(crate) fn write_approval_with(ws: &Workspace, tool: &str, path: &str, after: Option<Vec<u8>>) -> Vec<ApprovalRequest> {
    let exists = ws.exists(path);
    let proposal = after.map(|after| crate::tools::Proposal {
        path: path.into(),
        before: if exists { ws.read(path).ok() } else { None },
        after,
        pictures: Vec::new(),
    });
    vec![ApprovalRequest {
        tool: tool.into(),
        kind: if exists {
            ApprovalKind::OverwriteFile { path: path.into() }
        } else {
            ApprovalKind::CreateFile { path: path.into() }
        },
        summary: format!("{} {path}", if exists { "change" } else { "create" }),
        proposal,
    }]
}

fn list_files(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let dir = match a.str("dir").filter(|d| !d.trim().is_empty() && *d != "." && *d != "/") {
        Some(d) => ws.resolve(d)?,
        None => ws.root().to_path_buf(),
    };
    if !dir.is_dir() {
        return Err(format!("{} is not a directory", ws.relative(&dir)));
    }
    let recursive = a.bool_or("recursive", true);
    let mut out = Vec::new();
    walk(ws, &dir, recursive, &mut out, 0);
    out.sort();
    let mut s = String::new();
    let shown = out.len().min(500);
    for (path, size) in &out[..shown] {
        let _ = writeln!(s, "{path}  {size}");
    }
    if out.len() > shown {
        let _ = writeln!(s, "[... {} more files]", out.len() - shown);
    }
    if out.is_empty() {
        s.push_str("(no files; new_project creates a game project here)\n");
    }
    Ok(ToolOutput::text(s))
}

pub(crate) fn walk(ws: &Workspace, dir: &Path, recursive: bool, out: &mut Vec<(String, u64)>, depth: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        let path = e.path();
        if ft.is_symlink() {
            out.push((format!("{} -> (symbolic link, not followed)", ws.relative(&path)), 0));
            continue;
        }
        if ft.is_dir() {
            if depth == 0 && name == RESERVED_DIR {
                continue;
            }
            if name == ".git" || name == "target" {
                continue;
            }
            if recursive && depth < 12 {
                walk(ws, &path, recursive, out, depth + 1);
            } else {
                out.push((format!("{}/", ws.relative(&path)), 0));
            }
        } else if !name.ends_with(".ferrite-tmp") {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((ws.relative(&path), size));
        }
    }
}

fn read_file(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let path = a.req_str("path")?;
    let data = ws.read(path)?;
    let Ok(text) = String::from_utf8(data.clone()) else {
        let head: Vec<String> = data.iter().take(64).map(|b| format!("{b:02X}")).collect();
        return Ok(ToolOutput::text(format!("{path}: binary, {} bytes. First bytes: {}", data.len(), head.join(" "))));
    };
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    if total == 0 {
        return Ok(ToolOutput::text("(empty file)\n"));
    }
    let ranged = a.has("start_line") || a.has("max_lines") || a.has("end_line");
    if !ranged && text.len() <= WHOLE_FILE_CHARS {
        return Ok(ToolOutput::text(numbered(&lines, 0, total)));
    }
    let start = a.u64_or("start_line", 1).max(1) as usize;
    if start > total {
        return Err(format!("start_line {start} is past the end of {path} ({total} lines)"));
    }
    let (want_end, budget) = if !ranged {
        (HEAD_LINES.min(total), HEAD_CHARS)
    } else if let Some(e) = a.int("end_line") {
        if (e.max(1) as usize) < start {
            return Err(format!("end_line {e} is before start_line {start}"));
        }
        ((e as usize).min(total), RANGE_CHARS)
    } else {
        let max = a.u64_or("max_lines", if a.has("start_line") { 200 } else { 100 }).clamp(1, 5000) as usize;
        ((start - 1 + max).min(total), RANGE_CHARS)
    };
    // Whole lines up to the character budget (at least one).
    let mut end = start - 1;
    let mut used = 0;
    while end < want_end {
        let n = lines[end].len() + 7;
        if end >= start && used + n > budget {
            break;
        }
        used += n;
        end += 1;
    }
    let mut s = numbered(&lines, start - 1, end);
    if !ranged {
        let _ = writeln!(
            s,
            "[lines {start}-{end} of {total}: the file is long. Read the part you need with start_line and max_lines (or end_line).]"
        );
        let outline = outline(path, &lines);
        if !outline.is_empty() {
            let _ = writeln!(s, "Outline (line: {}):\n{outline}", if path.ends_with(".md") { "heading" } else { "label" });
        }
    } else if end < want_end {
        let _ = writeln!(s, "[lines {start}-{end} of {total}: cut at {budget} characters; continue with start_line={}]", end + 1);
    } else if start > 1 || end < total {
        let _ = writeln!(s, "[lines {start}-{end} of {total}]");
    }
    Ok(ToolOutput::text(s))
}

/// A file read without a range comes back whole up to this size.
const WHOLE_FILE_CHARS: usize = 10_000;
/// Otherwise its first lines (up to this many characters) and an outline.
const HEAD_LINES: usize = 100;
const HEAD_CHARS: usize = 5_000;
/// A requested range is cut at this size (with where to continue).
const RANGE_CHARS: usize = 12_000;
/// Most outline entries listed.
const OUTLINE_MAX: usize = 120;

/// Lines `from..to` (0-based, exclusive) with 1-based line numbers.
fn numbered(lines: &[&str], from: usize, to: usize) -> String {
    let mut s = String::new();
    for (i, l) in lines.iter().enumerate().take(to).skip(from) {
        let _ = writeln!(s, "{:5}|{l}", i + 1);
    }
    s
}

/// Where things are in a long file: global labels (`name:` in column 1)
/// in source files, headings in Markdown, `[sections]` in TOML.
fn outline(path: &str, lines: &[&str]) -> String {
    let md = path.ends_with(".md");
    let toml = path.ends_with(".toml");
    let mut entries: Vec<String> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let entry = if md {
            l.starts_with('#').then(|| l.trim().to_string())
        } else if toml {
            l.starts_with('[').then(|| l.trim().to_string())
        } else {
            let name: String = l.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
            let first = name.chars().next();
            (first.is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && l[name.len()..].starts_with(':')).then_some(name)
        };
        if let Some(e) = entry {
            entries.push(format!("{}: {e}", i + 1));
        }
    }
    let more = entries.len().saturating_sub(OUTLINE_MAX);
    entries.truncate(OUTLINE_MAX);
    let mut s = entries.join(if md || toml { "\n" } else { ", " });
    if more > 0 {
        let _ = write!(s, " [... {more} more]");
    }
    s
}

fn write_file(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let path = a.req_str("path")?;
    let content = a.req_str("content")?;
    if content.len() > MAX_WRITE {
        return Err(format!("content is {} bytes; the limit is {MAX_WRITE}", content.len()));
    }
    let replaced = ws.write(path, content.as_bytes())?;
    Ok(ToolOutput::text(format!(
        "{} {path} ({} lines, {} bytes)",
        if replaced { "replaced" } else { "created" },
        content.lines().count(),
        content.len()
    )))
}

/// One exact-string edit of patch_file.
struct Edit<'a> {
    old: &'a str,
    new: &'a str,
    all: bool,
}

/// patch_file's edits applied to the file's text (nothing written).
struct Patched {
    text: String,
    at_lines: Vec<usize>,
    replacements: usize,
    edits: usize,
}

fn patch_file(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let path = a.req_str("path")?;
    let Patched { text, at_lines, replacements, edits } = apply_patch(ws, a)?;
    let several = edits > 1;
    ws.write(path, text.as_bytes())?;
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let lines = text.lines().count();
    Ok(ToolOutput::text(if several {
        let at: Vec<String> = at_lines.iter().map(usize::to_string).collect();
        format!(
            "patched {path}: {}, {} (at lines {}); file now {lines} lines",
            plural(edits, "edit"),
            plural(replacements, "replacement"),
            at.join(", ")
        )
    } else {
        format!("patched {path}: {} (first at line {}); file now {lines} lines", plural(replacements, "replacement"), at_lines[0])
    }))
}

fn apply_patch(ws: &Workspace, a: &Args) -> Result<Patched, String> {
    let path = a.req_str("path")?;
    let edits: Vec<Edit> = if a.has("edits") {
        if a.has("old") || a.has("new") {
            return Err("give either old/new (one edit) or edits (several), not both".into());
        }
        a.array("edits")
            .iter()
            .map(|e| {
                let e = Args(e.as_object().ok_or("edits: each edit is an object")?);
                Ok(Edit { old: e.req_str("old")?, new: e.req_str("new")?, all: e.bool_or("replace_all", false) })
            })
            .collect::<Result<_, String>>()?
    } else {
        let missing = |k: &str| format!("missing '{k}' (or give edits)");
        vec![Edit {
            old: a.str("old").ok_or_else(|| missing("old"))?,
            new: a.str("new").ok_or_else(|| missing("new"))?,
            all: a.bool_or("replace_all", false),
        }]
    };
    let several = edits.len() > 1;
    let mut text = ws.read_text(path)?;
    let mut replacements = 0;
    let mut at_lines = Vec::new();
    for (i, e) in edits.iter().enumerate() {
        // Errors name the edit; nothing is written unless all apply.
        let which = if several { format!("edit {} of {}: ", i + 1, edits.len()) } else { String::new() };
        let none = if several { " (no edit was applied)" } else { "" };
        let after = if i > 0 { " after the earlier edits" } else { "" };
        if e.old.is_empty() {
            return Err(format!("{which}`old` is empty{none}"));
        }
        let count = text.matches(e.old).count();
        if count == 0 {
            // Help the model find what it meant.
            let first = e.old.lines().find(|l| !l.trim().is_empty()).unwrap_or(e.old).trim();
            let hint = text
                .lines()
                .enumerate()
                .find(|(_, l)| l.contains(first))
                .map(|(n, _)| format!(" (its first line occurs at line {}; check whitespace)", n + 1))
                .unwrap_or_default();
            return Err(format!("{which}`old` was not found in {path}{after}{hint}{none}"));
        }
        if count > 1 && !e.all {
            return Err(format!(
                "{which}`old` occurs {count} times in {path}{after}; add context to make it unique or set replace_all{none}"
            ));
        }
        at_lines.push(text.find(e.old).map(|p| text[..p].matches('\n').count() + 1).unwrap_or(1));
        text = if e.all { text.replace(e.old, e.new) } else { text.replacen(e.old, e.new, 1) };
        replacements += count;
    }
    Ok(Patched { text, at_lines, replacements, edits: edits.len() })
}
