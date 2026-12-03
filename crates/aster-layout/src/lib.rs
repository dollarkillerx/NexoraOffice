//! Page layout of Writer documents.
//!
//! Takes an [`aster_writer::Document`] and gives pages: what is drawn where,
//! and where every place in the text is. Lines are broken by `aster-text`.
//! Nothing here draws or knows about the GUI toolkit; `aster-surface` paints
//! the pages.
//!
//! ```ignore
//! let mut layouter = Layouter::new();
//! let layout = layouter.layout(&document);   // pages of display items
//! let caret = layout.caret(&pos);             // where a place is
//! let pos = layout.hit(page, x, y);           // which place is at a point
//! ```
//!
//! A [`Layouter`] keeps what it shaped. Blocks are behind `Arc`s, so after
//! an edit the unchanged ones are the same `Arc` and are not shaped again.
//!
//! Units are points (1/72 inch), the origin is a page's top-left corner and
//! y grows downwards. Word's behaviour is the reference; where this crate
//! simplifies, the module that does says so (see also the crate README).

mod cx;
mod display;
mod flow;
pub mod fonts;
mod graphic;
mod marks;
mod outline;
mod page_border;
mod query;
mod shape;
mod struck;
mod table;
mod textbox;
mod turned;

pub use cx::Layouter;
pub use display::{
    ChartItem, FrameItem, Item, LeaderItem, MARK_COLOR, MarkItem, MarkKind, ObjectItem, Page,
    PictureItem, PictureSource, Rect, Rgba, RuleStyle, ShapeItem, StrokeItem, TextItem, Turn,
};
pub use marks::MarkLabels;
pub use query::{Caret, GridRow, Layout, LinkRect, OutlineEntry, PageInfo, TableBorder, TableGrid};

#[cfg(test)]
mod border_tests;
#[cfg(test)]
mod fit_tests;
#[cfg(test)]
mod graphic_tests;
#[cfg(test)]
mod grid_tests;
#[cfg(test)]
mod hidden_tests;
#[cfg(test)]
mod markup_tests;
#[cfg(test)]
mod mirror_tests;
#[cfg(test)]
mod story_tests;
#[cfg(test)]
mod struck_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod textbox_tests;
#[cfg(test)]
mod turned_tests;
#[cfg(test)]
mod vsection_tests;
