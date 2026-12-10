//! `UndoStack<O>`: labelled undo and redo for any editor (UX.md §12.10).
//!
//! An editor's model implements [`Undoable`]: applying an operation
//! returns its exact inverse. The stack keeps (label, redo, undo) steps,
//! at least 100 deep; one step is a stroke, a drag, a transform or an
//! accepted AI proposal ("AI: …"). History lives with the asset, not the
//! widget: keep one stack per document.

/// A model whose changes are typed operations with inverses.
pub trait Undoable {
    type Op: Clone;
    /// Apply `op`; return the operation that undoes it. On error nothing
    /// changed.
    fn apply_op(&mut self, op: &Self::Op) -> Result<Self::Op, String>;
}

/// One step of the history.
#[derive(Clone, Debug, PartialEq)]
pub struct Step<O> {
    /// "fill", "move", "AI: longer wings".
    pub label: String,
    pub redo: O,
    pub undo: O,
    /// An accepted AI proposal.
    pub ai: bool,
}

/// The default depth (§12.10 asks for at least 100).
pub const DEPTH: usize = 200;

#[derive(Clone, Debug)]
pub struct UndoStack<O> {
    done: Vec<Step<O>>,
    undone: Vec<Step<O>>,
    pub limit: usize,
    /// `done.len()` when last saved; None when that state can no longer be
    /// reached (a new step after undoing past it, or trimmed away).
    saved: Option<usize>,
}

impl<O: Clone> Default for UndoStack<O> {
    fn default() -> Self {
        UndoStack::new()
    }
}

impl<O: Clone> UndoStack<O> {
    pub fn new() -> UndoStack<O> {
        UndoStack { done: Vec::new(), undone: Vec::new(), limit: DEPTH, saved: Some(0) }
    }

    /// Apply `op` to `target` and record it as one step.
    pub fn apply<T: Undoable<Op = O>>(&mut self, target: &mut T, label: impl Into<String>, op: O) -> Result<(), String> {
        let undo = target.apply_op(&op)?;
        self.record(label, op, undo);
        Ok(())
    }

    /// Record a step already applied (a stroke painted pixel by pixel).
    pub fn record(&mut self, label: impl Into<String>, redo: O, undo: O) {
        let label = label.into();
        let ai = label.starts_with("AI:");
        self.push(Step { label, redo, undo, ai });
    }

    fn push(&mut self, s: Step<O>) {
        // Editing after Undo discards the redo branch. If the saved version
        // was on that branch, reaching the same depth again cannot mark it clean.
        if self.saved.is_some_and(|n| n > self.done.len()) {
            self.saved = None;
        }
        self.undone.clear();
        self.done.push(s);
        if self.done.len() > self.limit {
            let cut = self.done.len() - self.limit;
            self.done.drain(..cut);
            self.saved = self.saved.and_then(|n| n.checked_sub(cut));
        }
    }

    /// Undo the last step; its label.
    pub fn undo<T: Undoable<Op = O>>(&mut self, target: &mut T) -> Option<String> {
        let s = self.done.pop()?;
        match target.apply_op(&s.undo) {
            Ok(_) => {
                let label = s.label.clone();
                self.undone.push(s);
                Some(label)
            }
            Err(_) => {
                // The model moved on in a way the step cannot follow: drop
                // the history rather than corrupt it.
                self.clear();
                None
            }
        }
    }

    /// Redo the last undone step; its label.
    pub fn redo<T: Undoable<Op = O>>(&mut self, target: &mut T) -> Option<String> {
        let s = self.undone.pop()?;
        match target.apply_op(&s.redo) {
            Ok(_) => {
                let label = s.label.clone();
                self.done.push(s);
                Some(label)
            }
            Err(_) => {
                self.clear();
                None
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// "Undo: fill" for the button's tooltip.
    pub fn undo_label(&self) -> Option<&str> {
        self.done.last().map(|s| s.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.undone.last().map(|s| s.label.as_str())
    }

    /// The steps done, oldest first (the history panel).
    pub fn done(&self) -> &[Step<O>] {
        &self.done
    }

    /// The steps undone, the next to redo last.
    pub fn undone(&self) -> &[Step<O>] {
        &self.undone
    }

    /// The model was saved now.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.done.len());
    }

    /// Is the model as last saved (by the history)?
    pub fn at_saved(&self) -> bool {
        self.saved == Some(self.done.len())
    }

    pub fn clear(&mut self) {
        self.done.clear();
        self.undone.clear();
        self.saved = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A counter whose ops add a number.
    struct N(i32);

    impl Undoable for N {
        type Op = i32;
        fn apply_op(&mut self, op: &i32) -> Result<i32, String> {
            if self.0 + op < 0 {
                return Err("negative".into());
            }
            self.0 += op;
            Ok(-op)
        }
    }

    #[test]
    fn undo_redo_and_labels() {
        let mut n = N(0);
        let mut u = UndoStack::new();
        u.apply(&mut n, "add 5", 5).unwrap();
        u.apply(&mut n, "add 2", 2).unwrap();
        assert!(u.apply(&mut n, "too far", -10).is_err());
        assert_eq!(n.0, 7);
        assert_eq!(u.undo_label(), Some("add 2"));
        assert_eq!(u.undo(&mut n).as_deref(), Some("add 2"));
        assert_eq!(n.0, 5);
        assert_eq!(u.redo_label(), Some("add 2"));
        assert_eq!(u.redo(&mut n).as_deref(), Some("add 2"));
        assert_eq!(n.0, 7);
        u.undo(&mut n);
        // A new step drops the redo branch.
        u.apply(&mut n, "add 1", 1).unwrap();
        assert!(!u.can_redo());
        assert_eq!(n.0, 6);
        assert_eq!(u.done().iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["add 5", "add 1"]);
    }

    #[test]
    fn saved_point_and_depth() {
        let mut n = N(0);
        let mut u = UndoStack::new();
        assert!(u.at_saved());
        u.apply(&mut n, "a", 1).unwrap();
        assert!(!u.at_saved());
        u.mark_saved();
        u.apply(&mut n, "b", 1).unwrap();
        u.undo(&mut n);
        assert!(u.at_saved());
        u.undo(&mut n);
        u.apply(&mut n, "c", 3).unwrap();
        assert!(!u.at_saved(), "the saved state is gone");
        u.record("AI: more", 4, -4);
        assert!(u.done().last().unwrap().ai);
        // Depth: at least 100 steps kept.
        let mut u2: UndoStack<i32> = UndoStack::new();
        let mut m = N(0);
        for _ in 0..250 {
            u2.apply(&mut m, "x", 1).unwrap();
        }
        assert_eq!(u2.done().len(), DEPTH);
        const { assert!(DEPTH >= 100) };
        while u2.undo(&mut m).is_some() {}
        assert_eq!(m.0, 250 - DEPTH as i32);
    }
}
