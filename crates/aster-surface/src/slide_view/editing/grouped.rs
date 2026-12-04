//! Several commands as one step of undo, for a dialog that changes more
//! than one thing at once (bullet, colour and size; the four margins of a
//! cell; a border look and the edges it goes on).

use super::SlideView;

impl SlideView {
    /// Run `f`, which calls the view's commands on the text or the table
    /// with the selection, and make everything they changed one step of
    /// undo, which restores the selection from before. Returns whether
    /// anything changed. A composition in progress is committed first.
    /// Use it only with commands that edit the current slide (all the text,
    /// table and shape commands do); a step that is not an edit of the slide
    /// is not joined.
    pub fn grouped(&mut self, f: impl FnOnce(&mut SlideView)) -> bool {
        self.commit_preedit();
        let saved = self.selection.clone();
        let depth = self.history.undo.len();
        f(self);
        if self.history.undo.len() <= depth {
            return false;
        }
        self.selection = saved.clone();
        self.join_steps(depth, saved)
    }
}
