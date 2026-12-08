//! Proposals: a change set for one asset file that someone (the AI
//! designer, a script) offers and the user accepts or rejects. Nothing in
//! a proposal applies itself: [`Proposal::preview`] gives before and after
//! pictures with the changed pixels outlined and the cost delta, and
//! [`Proposal::to_op`] the operation that Accept applies as one undo step
//! labelled "AI: …".
//!
//! The AI's `gfx_propose` tool (ferrite-ai) builds one from its input and
//! puts the pictures on the designer's approval card; the studio takes the
//! accepted change as an undo step. A proposal also has a text form (for
//! scripts, tests and the record):
//!
//! ```text
//! # A proposed change to a graphics file.
//! proposal 1
//! id p3
//! file gfx/hero.anim
//! summary Longer wings on both frames
//! status pending
//! rename fly_a wing_a
//! remove old
//! items
//! image wing_a 16 8 hot 8 4 box -6 -3 12 6 shifts 8
//! |...                |
//! ```
//!
//! `items` is followed by format-2 item blocks (see [`crate::text`]):
//! each replaces the item of its name, or is added.

use std::fmt::Write as _;

use zx_gfx::Image;

use crate::cost::{KitCosts, delta_text, item_cost};
use crate::model::*;
use crate::ops::Op;
use crate::render::{self, Look};
use crate::style::StyleSheet;
use crate::target::Target;

/// The last accepted change the AI wrote to an asset file, in the
/// project: the file's project-relative path, then the summary. The studio
/// reads it to name the undo step ("AI: …") when it reloads that file.
pub const LAST_CHANGE: &str = ".ferrite/gfx-change.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProposalStatus {
    Pending,
    Accepted,
    Rejected,
}

impl ProposalStatus {
    pub fn word(self) -> &'static str {
        match self {
            ProposalStatus::Pending => "pending",
            ProposalStatus::Accepted => "accepted",
            ProposalStatus::Rejected => "rejected",
        }
    }

    pub fn from_word(w: &str) -> Option<ProposalStatus> {
        [ProposalStatus::Pending, ProposalStatus::Accepted, ProposalStatus::Rejected].into_iter().find(|s| s.word() == w)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    /// `p1`, `p2`…: also its file name.
    pub id: String,
    /// The asset file it changes, project-relative.
    pub file: String,
    /// What it does, in a line (the undo label after "AI: ").
    pub summary: String,
    pub status: ProposalStatus,
    pub renames: Vec<(String, String)>,
    pub removes: Vec<String>,
    /// Format-2 item blocks (read against the document when previewed).
    pub items: String,
    /// Why it was rejected, or a note from the user.
    pub note: String,
}

/// What a proposal does to one item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Changed,
    Removed,
    Renamed,
}

impl ChangeKind {
    pub fn word(self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Changed => "changed",
            ChangeKind::Removed => "removed",
            ChangeKind::Renamed => "renamed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Change {
    pub name: String,
    pub kind: ChangeKind,
    pub before: Option<Image>,
    /// With the changed pixels outlined.
    pub after: Option<Image>,
    pub changed_px: usize,
    /// "+64 bytes, ZX0 +21, +180 T a frame".
    pub cost: String,
}

#[derive(Clone, Debug)]
pub struct Preview {
    pub changes: Vec<Change>,
    /// The operation Accept applies (one undo step).
    pub op: Op,
    /// The document as it would be.
    pub after: Document,
}

impl Proposal {
    pub fn new(id: &str, file: &str, summary: &str) -> Proposal {
        Proposal {
            id: id.to_string(),
            file: file.to_string(),
            summary: summary.to_string(),
            status: ProposalStatus::Pending,
            renames: Vec::new(),
            removes: Vec::new(),
            items: String::new(),
            note: String::new(),
        }
    }

    /// The undo step's label.
    pub fn label(&self) -> String {
        format!("AI: {}", self.summary)
    }

    pub fn to_text(&self) -> String {
        let mut o = String::from("# A proposed change to a graphics file.\nproposal 1\n");
        let _ = writeln!(o, "id {}", self.id);
        let _ = writeln!(o, "file {}", self.file);
        let _ = writeln!(o, "summary {}", self.summary.replace('\n', " "));
        let _ = writeln!(o, "status {}", self.status.word());
        if !self.note.is_empty() {
            let _ = writeln!(o, "note {}", self.note.replace('\n', " "));
        }
        for (a, b) in &self.renames {
            let _ = writeln!(o, "rename {a} {b}");
        }
        for r in &self.removes {
            let _ = writeln!(o, "remove {r}");
        }
        if !self.items.trim().is_empty() {
            o += "items\n";
            o += self.items.trim_end();
            o.push('\n');
        }
        o
    }

    pub fn parse(text: &str) -> Result<Proposal, String> {
        let mut p = Proposal::new("", "", "");
        let mut lines = text.lines().enumerate();
        let mut seen_version = false;
        for (n, raw) in lines.by_ref() {
            let t = raw.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let (k, v) = t.split_once(' ').map(|(k, v)| (k, v.trim())).unwrap_or((t, ""));
            let bad = |m: &str| format!("proposal line {}: {m}", n + 1);
            match k {
                "proposal" => {
                    if v != "1" {
                        return Err(bad(&format!("proposal {v}: this studio reads proposal 1")));
                    }
                    seen_version = true;
                }
                "id" => p.id = v.to_string(),
                "file" => p.file = v.to_string(),
                "summary" => p.summary = v.to_string(),
                "note" => p.note = v.to_string(),
                "status" => p.status = ProposalStatus::from_word(v).ok_or_else(|| bad("status: pending, accepted or rejected"))?,
                "rename" => {
                    let (a, b) = v.split_once(' ').ok_or_else(|| bad("rename OLD NEW"))?;
                    p.renames.push((a.trim().to_string(), b.trim().to_string()));
                }
                "remove" => p.removes.push(v.to_string()),
                "items" => break,
                _ => return Err(bad(&format!("'{k}': not a proposal line"))),
            }
        }
        if !seen_version {
            return Err("not a proposal (no 'proposal 1' line)".into());
        }
        if p.id.is_empty() || p.file.is_empty() {
            return Err("a proposal needs an id and a file".into());
        }
        p.items = lines.map(|(_, l)| l).collect::<Vec<_>>().join("\n");
        if !p.items.is_empty() {
            p.items.push('\n');
        }
        Ok(p)
    }

    /// The operation that makes the change (renames, then the items, then
    /// removals), checked against the document.
    pub fn to_op(&self, doc: &Document) -> Result<Op, String> {
        let mut ops = Vec::new();
        for (a, b) in &self.renames {
            ops.push(Op::Rename { from: a.clone(), to: b.clone() });
        }
        // Items are read against the document as renamed.
        let mut renamed = doc.clone();
        for (a, b) in &self.renames {
            renamed.rename(a, b)?;
        }
        if !self.items.trim().is_empty() {
            for it in crate::text::parse_items(&self.items, &renamed)? {
                ops.push(Op::Put { item: it, at: None });
            }
        }
        for r in &self.removes {
            ops.push(Op::Remove { name: r.clone() });
        }
        if ops.is_empty() {
            return Err("the proposal changes nothing".into());
        }
        let op = Op::Batch(ops);
        let mut after = doc.clone();
        after.apply(&op)?;
        after.check()?;
        Ok(op)
    }

    /// Before and after pictures, changed pixels and cost per item.
    pub fn preview(&self, doc: &Document, target: Target, style: &StyleSheet, scale: usize) -> Result<Preview, String> {
        let op = self.to_op(doc)?;
        let mut after = doc.clone();
        after.apply(&op)?;
        let look = Look::spectrum(scale, style.ink_or_default(), style.paper_or_default());
        let kit = KitCosts::builtin();
        let mut changes = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for (a, b) in &self.renames {
            changes.push(Change {
                name: format!("{a} → {b}"),
                kind: ChangeKind::Renamed,
                before: None,
                after: None,
                changed_px: 0,
                cost: String::new(),
            });
            names.push(b.clone());
        }
        for it in &after.items {
            let name = it.name().to_string();
            // The item as it was (under its old name when renamed).
            let old_name = self.renames.iter().find(|(_, b)| *b == name).map(|(a, _)| a.clone()).unwrap_or(name.clone());
            let before = doc.get(&old_name);
            if before.is_some_and(|b| {
                let mut b = b.clone();
                b.set_name(&name);
                &b == it
            }) {
                continue;
            }
            let after_img = render::item(&after, it, look);
            let before_img = before.map(|b| render::item(doc, b, look));
            let (outlined, n) = match &before_img {
                Some(b) => render::outline_changes(b, &after_img, scale),
                None => (after_img.clone(), 0),
            };
            let cb = before.map(|b| item_cost(doc, b, target, style, kit));
            let ca = item_cost(&after, it, target, style, kit);
            changes.push(Change {
                name: name.clone(),
                kind: if before.is_some() { ChangeKind::Changed } else { ChangeKind::Added },
                before: before_img,
                after: Some(outlined),
                changed_px: n,
                cost: delta_text(cb.as_ref(), Some(&ca)),
            });
        }
        for r in &self.removes {
            if let Some(b) = doc.get(r) {
                let cb = item_cost(doc, b, target, style, kit);
                changes.push(Change {
                    name: r.clone(),
                    kind: ChangeKind::Removed,
                    before: Some(render::item(doc, b, look)),
                    after: None,
                    changed_px: 0,
                    cost: delta_text(Some(&cb), None),
                });
            }
        }
        Ok(Preview { changes, op, after })
    }
}

/// The next free id among existing ones (`p1`, `p2`…).
pub fn next_id<'a>(existing: impl IntoIterator<Item = &'a str>) -> String {
    let n = existing.into_iter().filter_map(|s| s.strip_prefix('p')?.parse::<u32>().ok()).max().unwrap_or(0);
    format!("p{}", n + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::UndoStack;

    fn doc() -> Document {
        crate::text::parse(
            "format 2\n\nimage a 8 2 hot 4 1 box -3 -1 6 2 shifts 8\n|########|\n|#......#|\n\nimage b 8 1 hot 4 0 box -3 0 6 1 shifts 8\n|..##..##|\n\nanim run\nshow a 4\nshow b 4\nloop 0\n",
        )
        .unwrap()
    }

    #[test]
    fn round_trip_and_apply_as_one_step() {
        let mut p = Proposal::new("p1", "gfx/x.zxa", "thicker a");
        p.renames.push(("b".into(), "bee".into()));
        p.items = "image a 8 2 hot 4 1 box -3 -1 6 2 shifts 8\n|########|\n|########|\n".into();
        let text = p.to_text();
        let q = Proposal::parse(&text).unwrap();
        assert_eq!(q, p);
        let mut d = doc();
        let original = d.clone();
        let pv = q.preview(&d, Target::Zx48, &StyleSheet::default(), 4).unwrap();
        let kinds: Vec<_> = pv.changes.iter().map(|c| (c.name.as_str(), c.kind)).collect();
        assert!(kinds.contains(&("a", ChangeKind::Changed)), "{kinds:?}");
        assert!(kinds.iter().any(|k| k.1 == ChangeKind::Renamed));
        let a = pv.changes.iter().find(|c| c.name == "a").unwrap();
        assert_eq!(a.changed_px, 6);
        assert!(a.cost.contains("bytes"));
        // The animation follows the rename.
        assert!(pv.after.anim("run").unwrap().spans().iter().any(|s| s.1 == "bee"));
        // Accept: one undo step; undo restores the document exactly.
        let mut u = UndoStack::new();
        u.apply(&mut d, q.label(), pv.op).unwrap();
        assert_eq!(u.undo_label(), Some("AI: thicker a"));
        assert!(u.done()[0].ai);
        assert_ne!(d, original);
        u.undo(&mut d);
        assert_eq!(d, original);
        assert_eq!(next_id(["p1", "p7", "x"]), "p8");
    }

    #[test]
    fn bad_proposals_are_refused() {
        let d = doc();
        let mut p = Proposal::new("p2", "x.zxa", "remove a used image");
        p.removes.push("a".into());
        assert!(p.to_op(&d).is_err(), "run still shows a");
        let empty = Proposal::new("p3", "x.zxa", "nothing");
        assert!(empty.to_op(&d).is_err());
        assert!(Proposal::parse("id p1\nfile x\n").is_err());
        assert!(Proposal::parse("proposal 1\nid p1\nfile x\nstatus maybe\n").is_err());
    }
}
