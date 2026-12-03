//! The caret and hidden text.
//!
//! Hidden text ([`aster_writer::RunLook::hidden`]) is drawn, with a dotted
//! underline, only while formatting marks are on; with the marks off it takes
//! no room. The rules for the marks off, in one place:
//!
//! * The caret never rests inside a hidden stretch (hidden runs that touch
//!   are one stretch): an arrow key, a word move, Home, End, a click or an
//!   end of a selection that would land inside goes to the edge of the
//!   stretch, so the stretch is one step. A selection shrinks to the edges
//!   (it takes in hidden text only when it spans the whole stretch).
//! * Text typed at either edge of a stretch (or inside one, which can only
//!   happen if the caret was put there before the marks were turned off) is
//!   not hidden.
//! * Backspace and Delete with only a caret delete what is shown and nothing
//!   hidden, as Word does: the range a key would delete (a character, a
//!   word, to the line's end) is cut short at the edge of a hidden stretch,
//!   and where the stretch is right next to the caret the key only moves the
//!   caret over it (the next press deletes the shown character beyond).
//!   Deleting a selection takes whatever it spans.
//!
//! With the marks on none of this applies: hidden text is shown, the caret
//! goes through it and text typed inside it is hidden too.

use aster_writer::Pos;

use super::DocView;

/// Which edge of a hidden stretch a caret inside it goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bias {
    /// The start of the stretch.
    Back,
    /// The end of the stretch.
    Forward,
    /// The nearer edge (the start when both are as near).
    Nearest,
}

/// What a deleting key does next to a hidden stretch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Clip {
    /// Delete up to this offset (the range as asked, or cut short).
    To(usize),
    /// Delete nothing; the caret goes to this offset, over the stretch.
    Skip(usize),
}

impl DocView {
    /// The hidden stretches of the paragraph of `pos` that count now: none
    /// while marks are on.
    fn hidden_now(&self, pos: &Pos) -> Vec<(usize, usize)> {
        if self.show_marks() {
            return Vec::new();
        }
        self.document
            .paragraph(&pos.path)
            .map(|p| p.hidden_stretches())
            .unwrap_or_default()
    }

    /// `pos`, or the edge of the hidden stretch it is inside (marks off).
    pub(super) fn snap_hidden(&self, pos: Pos, bias: Bias) -> Pos {
        let at = pos.offset;
        let Some(&(start, end)) = self
            .hidden_now(&pos)
            .iter()
            .find(|(s, e)| *s < at && at < *e)
        else {
            return pos;
        };
        let offset = match bias {
            Bias::Back => start,
            Bias::Forward => end,
            Bias::Nearest if end - at < at - start => end,
            Bias::Nearest => start,
        };
        Pos::new(pos.path, offset)
    }

    /// The ends of a selection with both put outside hidden stretches: the
    /// selection shrinks to the edges; a caret goes to the nearer edge.
    pub(super) fn snap_selection(&self, anchor: Pos, focus: Pos) -> (Pos, Pos) {
        if self.show_marks() {
            return (anchor, focus);
        }
        if anchor == focus {
            let both = self.snap_hidden(focus, Bias::Nearest);
            return (both.clone(), both);
        }
        let (a_bias, f_bias) = if anchor < focus {
            (Bias::Forward, Bias::Back)
        } else {
            (Bias::Back, Bias::Forward)
        };
        let (a, f) = (
            self.snap_hidden(anchor.clone(), a_bias),
            self.snap_hidden(focus.clone(), f_bias),
        );
        // Both ends were inside one stretch: nothing is left of it.
        if (anchor < focus) != (a < f) && a != f {
            let caret = self.snap_hidden(focus, Bias::Nearest);
            return (caret.clone(), caret);
        }
        (a, f)
    }

    /// Backspace with a caret at `at`: the offset `target` (before it) is
    /// where the key would delete to; cut short at a hidden stretch.
    pub(super) fn clip_backward(&self, at: &Pos, target: usize) -> Clip {
        let hit = self
            .hidden_now(at)
            .into_iter()
            .rev()
            .find(|(s, e)| *e > target && *s < at.offset);
        match hit {
            None => Clip::To(target),
            Some((s, e)) if e >= at.offset => Clip::Skip(s),
            Some((_, e)) => Clip::To(e),
        }
    }

    /// Delete with a caret at `at`: the offset `target` (after it) is where
    /// the key would delete to; cut short at a hidden stretch.
    pub(super) fn clip_forward(&self, at: &Pos, target: usize) -> Clip {
        let hit = self
            .hidden_now(at)
            .into_iter()
            .find(|(s, e)| *s < target && *e > at.offset);
        match hit {
            None => Clip::To(target),
            Some((s, e)) if s <= at.offset => Clip::Skip(e),
            Some((s, _)) => Clip::To(s),
        }
    }

    /// Put a caret that is inside hidden text out of it (the marks were
    /// just turned off).
    pub(super) fn leave_hidden_text(&mut self) {
        let Some(sel) = self.sel.clone() else {
            return;
        };
        let (anchor, focus) = self.snap_selection(sel.anchor.clone(), sel.focus.clone());
        if anchor != sel.anchor || focus != sel.focus {
            self.set_sel(anchor, focus);
        }
    }
}
