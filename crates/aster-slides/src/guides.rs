//! Drawing guides: the straight lines a person puts on the slides of a
//! presentation to line shapes up with.
//!
//! A file has them in two places. PowerPoint 2013 and later writes them in
//! an extension of `ppt/presentation.xml` (`p15:sldGuideLst`, one
//! `p15:guide` each with an `id`, a position, `orient="horz"` for a
//! horizontal line and a colour); PowerPoint 2010 and before kept them in
//! the view properties (`ppt/viewProps.xml`, `p:guide`). Both give the
//! position in master units, 1/576 inch (1587.5 EMU), counted from the
//! top-left corner of the slide; here it is EMU. [`Guide::origin`] says
//! where a guide came from, so that the saver writes it back there.
//!
//! The guides belong to the presentation, not to a slide: they show on
//! every slide, in the editor only.

use crate::Presentation;

/// The ids of guides read from the older place (the view properties, which
/// give them none) are this number plus their place in that list: they stay
/// the same however the other guides change, which is how the saver finds
/// them again. Ids of the newer place stay below it.
pub const LEGACY_ID_BASE: u32 = 1_000_000;

/// EMU in one master unit (1/576 inch), twice: `pos * UNIT / 2` is EMU.
const UNIT_TWICE: i64 = 3175;

/// Which way a guide runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GuideOrientation {
    /// A line from left to right; its position is the distance from the top.
    Horizontal,
    /// A line from top to bottom; its position is the distance from the left.
    Vertical,
}

/// Where the file keeps a guide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum GuideOrigin {
    /// `p15:sldGuideLst` in `presentation.xml`: PowerPoint 2013 and later.
    /// A guide made here goes there.
    #[default]
    Presentation,
    /// `p:guideLst` in `viewProps.xml`: PowerPoint 2010 and before.
    ViewProps,
}

/// One guide.
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    /// The file's `id` (unique among the guides of the presentation); a
    /// guide read from the view properties has none there and gets
    /// [`LEGACY_ID_BASE`] plus its place in the list.
    pub id: u32,
    pub orientation: GuideOrientation,
    /// Distance from the top (horizontal guide) or left (vertical guide) of
    /// the slide, EMU. May be off the slide.
    pub position: i64,
    /// The colour the file gives it (red, green, blue), when it is a plain
    /// RGB one; `None` is drawn in [`DEFAULT_COLOR`].
    pub color: Option<[u8; 3]>,
    pub origin: GuideOrigin,
}

/// What a guide without a colour is drawn in: the grey PowerPoint gives its
/// first guides.
pub const DEFAULT_COLOR: [u8; 3] = [0xA4, 0xA3, 0xA4];

impl Guide {
    pub fn new(orientation: GuideOrientation, position: i64) -> Self {
        Self {
            id: 0,
            orientation,
            position,
            color: None,
            origin: GuideOrigin::Presentation,
        }
    }

    /// The colour to draw it in.
    pub fn draw_color(&self) -> [u8; 3] {
        self.color.unwrap_or(DEFAULT_COLOR)
    }
}

/// A position of the file (master units) as EMU, clamped so that arithmetic
/// on it cannot overflow.
pub fn units_to_emu(units: i64) -> i64 {
    let units = units.clamp(-1_000_000_000, 1_000_000_000);
    (units * UNIT_TWICE + units.signum()) / 2
}

/// EMU as the file's master units, rounded.
pub fn emu_to_units(emu: i64) -> i64 {
    let emu = emu.clamp(-1_000_000_000_000, 1_000_000_000_000);
    let twice = emu * 2;
    (twice + UNIT_TWICE / 2 * twice.signum()) / UNIT_TWICE
}

impl Presentation {
    /// The guides on the slides, in the order of the file.
    pub fn guides(&self) -> &[Guide] {
        &self.guides
    }

    /// A free guide id: one more than the greatest of the newer place's
    /// ids, at least 1.
    pub fn free_guide_id(&self) -> u32 {
        self.guides
            .iter()
            .map(|g| g.id)
            .filter(|id| *id < LEGACY_ID_BASE)
            .max()
            .map_or(1, |m| m.saturating_add(1))
    }

    /// Add a guide at `position` (EMU); returns its index.
    pub fn add_guide(&mut self, orientation: GuideOrientation, position: i64) -> usize {
        let mut guide = Guide::new(orientation, position);
        guide.id = self.free_guide_id();
        self.guides.push(guide);
        self.guides.len() - 1
    }

    /// Take a guide away; whether there was one.
    pub fn remove_guide(&mut self, index: usize) -> bool {
        if index < self.guides.len() {
            self.guides.remove(index);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_and_emu_go_both_ways() {
        // The centre of a 16:9 slide in master units.
        assert_eq!(units_to_emu(3840), 6_096_000);
        assert_eq!(units_to_emu(2160), 3_429_000);
        assert_eq!(emu_to_units(6_096_000), 3840);
        for units in [-5000, -1, 0, 1, 2, 3, 721, 3839, 7681] {
            assert_eq!(emu_to_units(units_to_emu(units)), units, "{units}");
        }
        // Absurd values do not overflow.
        let _ = units_to_emu(i64::MAX);
        let _ = emu_to_units(i64::MIN);
    }

    #[test]
    fn guides_get_free_ids_and_come_off() {
        let mut deck = Presentation::default();
        assert_eq!(deck.add_guide(GuideOrientation::Vertical, 100), 0);
        assert_eq!(deck.add_guide(GuideOrientation::Horizontal, 200), 1);
        assert_eq!(deck.guides()[0].id, 1);
        assert_eq!(deck.guides()[1].id, 2);
        assert!(deck.remove_guide(0));
        assert!(!deck.remove_guide(5));
        assert_eq!(deck.free_guide_id(), 3);
    }
}
