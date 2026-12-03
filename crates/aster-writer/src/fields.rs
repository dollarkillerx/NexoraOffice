//! Which properties a style or a piece of direct formatting sets.
//!
//! The model's looks and properties are final: what the document defaults,
//! styles and direct formatting add up to. To change a style and resolve
//! everything that takes its look from it again, the model also keeps *which
//! fields* each layer sets: a style says which fields it sets itself
//! ([`crate::Style::own_para`], [`crate::Style::own_run`]), and a paragraph
//! or run read from a file says which fields its own formatting sets
//! ([`crate::ParaSource::direct`], [`crate::RunSource::direct`]). A field
//! that no layer between the style and the paragraph sets follows the style.

use crate::{ParaProps, RunLook};

macro_rules! flags {
    ($name:ident { $($(#[$doc:meta])* $konst:ident = $bit:expr),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub struct $name(pub u32);

        impl $name {
            $( $(#[$doc])* pub const $konst: $name = $name(1 << $bit); )+
            pub const NONE: $name = $name(0);
            pub const ALL: $name = $name(0 $(| (1 << $bit))+);

            pub fn contains(self, other: $name) -> bool {
                self.0 & other.0 == other.0
            }

            pub fn intersects(self, other: $name) -> bool {
                self.0 & other.0 != 0
            }

            pub fn is_empty(self) -> bool {
                self.0 == 0
            }

            pub fn union(self, other: $name) -> $name {
                $name(self.0 | other.0)
            }

            pub fn without(self, other: $name) -> $name {
                $name(self.0 & !other.0)
            }

            pub fn insert(&mut self, other: $name) {
                self.0 |= other.0;
            }
        }
    };
}

flags!(ParaFields {
    ALIGN = 0,
    LEFT = 1,
    RIGHT = 2,
    FIRST = 3,
    /// The space before, and whether it is automatic.
    BEFORE = 4,
    AFTER = 5,
    LINE = 6,
    CONTEXTUAL = 7,
    KEEP_NEXT = 8,
    KEEP_LINES = 9,
    PAGE_BREAK = 10,
    WIDOW = 11,
    OUTLINE = 12,
    /// The list (`numPr`).
    NUM = 13,
    TABS = 14,
    BORDERS = 15,
    SHADING = 16,
    SNAP = 17,
});

flags!(RunFields {
    FONT = 0,
    EAST_ASIAN_FONT = 1,
    SIZE = 2,
    BOLD = 3,
    ITALIC = 4,
    UNDERLINE = 5,
    STRIKE = 6,
    DOUBLE_STRIKE = 7,
    COLOR = 8,
    HIGHLIGHT = 9,
    SHADING = 10,
    POSITION = 11,
    CAPS = 12,
    SMALL_CAPS = 13,
    HIDDEN = 14,
    SPACING = 15,
    SCALE = 16,
    RAISE = 17,
});

macro_rules! para_table {
    ($m:ident) => {
        $m! {
            ALIGN: align;
            LEFT: indent_left;
            RIGHT: indent_right;
            FIRST: first_line;
            BEFORE: space_before, space_before_auto;
            AFTER: space_after, space_after_auto;
            LINE: line;
            CONTEXTUAL: contextual_spacing;
            KEEP_NEXT: keep_next;
            KEEP_LINES: keep_lines;
            PAGE_BREAK: page_break_before;
            WIDOW: widow_control;
            OUTLINE: outline_level;
            TABS: tabs;
            BORDERS: borders, border_between;
            SHADING: shading;
            SNAP: snap_to_grid;
        }
    };
}

macro_rules! run_table {
    ($m:ident) => {
        $m! {
            FONT: font;
            EAST_ASIAN_FONT: east_asian_font;
            SIZE: size;
            BOLD: bold;
            ITALIC: italic;
            UNDERLINE: underline;
            STRIKE: strike;
            DOUBLE_STRIKE: double_strike;
            COLOR: color;
            HIGHLIGHT: highlight;
            SHADING: shading;
            POSITION: position;
            CAPS: caps;
            SMALL_CAPS: small_caps;
            HIDDEN: hidden;
            SPACING: spacing;
            SCALE: scale;
            RAISE: raise;
        }
    };
}

impl ParaFields {
    /// The fields in which `a` and `b` differ. The list (`NUM`) is not
    /// compared: a style's list is not something a style change moves.
    pub fn differing(a: &ParaProps, b: &ParaProps) -> ParaFields {
        let mut out = ParaFields::NONE;
        macro_rules! diff {
            ($($flag:ident: $($field:ident),+;)+) => {
                $( if $(a.$field != b.$field)||+ { out.insert(ParaFields::$flag); } )+
            };
        }
        para_table!(diff);
        out
    }

    /// Copy the fields in `fields` from `from` into `to`.
    pub fn copy(fields: ParaFields, from: &ParaProps, to: &mut ParaProps) {
        macro_rules! copy {
            ($($flag:ident: $($field:ident),+;)+) => {
                $( if fields.contains(ParaFields::$flag) { $( to.$field = from.$field.clone(); )+ } )+
            };
        }
        para_table!(copy);
    }
}

impl RunFields {
    /// The fields in which `a` and `b` differ.
    pub fn differing(a: &RunLook, b: &RunLook) -> RunFields {
        let mut out = RunFields::NONE;
        macro_rules! diff {
            ($($flag:ident: $($field:ident),+;)+) => {
                $( if $(a.$field != b.$field)||+ { out.insert(RunFields::$flag); } )+
            };
        }
        run_table!(diff);
        out
    }

    /// Copy the fields in `fields` from `from` into `to`.
    pub fn copy(fields: RunFields, from: &RunLook, to: &mut RunLook) {
        macro_rules! copy {
            ($($flag:ident: $($field:ident),+;)+) => {
                $( if fields.contains(RunFields::$flag) { $( to.$field = from.$field.clone(); )+ } )+
            };
        }
        run_table!(copy);
    }
}

/// A style's change since the file was read, for saving: the fields of its
/// definition that were set, or the whole style when it was added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleEdit {
    pub id: std::sync::Arc<str>,
    /// The style was made here: written whole, appended to the part.
    pub added: bool,
    pub para: ParaFields,
    pub run: RunFields,
    /// The style after it (`w:next`) was set.
    pub next: bool,
    /// The style it is based on (`w:basedOn`) was set.
    pub based_on: bool,
}
