//! Changes to the deck as a whole: a slide's background, whether it shows
//! the layout's graphics, and the size of the slides.
//!
//! # Slide size
//!
//! [`Presentation::set_slide_size`] moves and scales the frames of every
//! slide, layout and master about the centre of the page, as PowerPoint
//! does when the size changes:
//!
//! - [`SizeScale::Fit`] ("Ensure Fit") scales everything by one factor, the
//!   smaller of the new width over the old and the new height over the
//!   old, so that the content fits the new page in both directions, and
//!   centres it.
//! - [`SizeScale::Keep`] leaves every frame as it is in size and centres
//!   the old page on the new one.
//!
//! Frames move, and "Ensure Fit" scales the text and the lines with them (as
//! PowerPoint does): the font size of every run, of the end mark of
//! every paragraph and of what each level of a text body inherits, and the
//! widths of outlines, by the same factor ([`scale_points`]; sizes are
//! rounded to hundredths of a point and kept between 1 and 4000). The
//! saver writes the sizes (`sz`) of the runs that changed and scales every
//! `sz` and every line width (`w`) of the slide, layout and master parts, so
//! that the sizes text inherits from its layout and master follow. Not
//! scaled: the spacing before and after paragraphs and the margins and
//! indents, the insets of text boxes, the sizes of bullets, the line widths
//! the theme gives and the borders of table cells. A table's column widths
//! and row heights follow its frame.
//!
//! The frames of the shapes read from a file move together with what was
//! read of them ([`crate::ShapeSource::frame`] and `group`), so that the
//! saver sees a shape the size change moved as unchanged and rewrites only
//! the part's transforms in one pass (the [`SizeMap`] kept in the
//! presentation tells it how). A shape the user changes afterwards is
//! written from its new frame as any other edit.

use std::sync::Arc;

use crate::{
    Fill, Frame, Layout, PictureFill, Presentation, Rgba, Shape, Slide, Table, TextBody,
};

/// 16:9, 13.333 by 7.5 inches.
pub const WIDESCREEN: (i64, i64) = (12_192_000, 6_858_000);
/// 4:3, 10 by 7.5 inches.
pub const STANDARD: (i64, i64) = (9_144_000, 6_858_000);
/// 16:10, 10 by 6.25 inches.
pub const SIXTEEN_TEN: (i64, i64) = (9_144_000, 5_715_000);
/// A4 paper, 297 by 210 millimetres.
pub const A4: (i64, i64) = (10_692_130, 7_560_310);
/// The least and the most PowerPoint takes for one side, EMU (1 to 56
/// inches).
pub const MIN_SIDE: i64 = 914_400;
pub const MAX_SIDE: i64 = 51_206_400;

/// How the content follows a change of the slide size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeScale {
    /// Scale everything to fit the new page.
    Fit,
    /// Keep every frame's size, centred on the new page.
    Keep,
}

/// A change of place and scale: `x' = scale * x + dx` for positions, `w' =
/// scale * w` for sizes (EMU).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeMap {
    pub scale: f64,
    pub dx: f64,
    pub dy: f64,
}

impl Default for SizeMap {
    fn default() -> Self {
        Self {
            scale: 1.0,
            dx: 0.0,
            dy: 0.0,
        }
    }
}

impl SizeMap {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// The map for going from `old` to `new` pages.
    pub fn between(old: (i64, i64), new: (i64, i64), mode: SizeScale) -> Self {
        let (ow, oh) = (old.0.max(1) as f64, old.1.max(1) as f64);
        let (nw, nh) = (new.0 as f64, new.1 as f64);
        let scale = match mode {
            SizeScale::Fit => (nw / ow).min(nh / oh),
            SizeScale::Keep => 1.0,
        };
        Self {
            scale,
            dx: (nw - scale * ow) / 2.0,
            dy: (nh - scale * oh) / 2.0,
        }
    }

    /// This map, then `next`.
    pub fn then(self, next: SizeMap) -> Self {
        Self {
            scale: self.scale * next.scale,
            dx: next.scale * self.dx + next.dx,
            dy: next.scale * self.dy + next.dy,
        }
    }

    pub fn x(&self, x: i64) -> i64 {
        (self.scale * x as f64 + self.dx).round() as i64
    }

    pub fn y(&self, y: i64) -> i64 {
        (self.scale * y as f64 + self.dy).round() as i64
    }

    /// A length (a width, a height, a column width).
    pub fn length(&self, length: i64) -> i64 {
        (self.scale * length as f64).round() as i64
    }

    pub fn frame(&self, frame: Frame) -> Frame {
        Frame::new(
            self.x(frame.x),
            self.y(frame.y),
            self.length(frame.width),
            self.length(frame.height),
        )
    }
}

impl Presentation {
    /// Whether `size` is a slide size PowerPoint takes.
    pub fn is_valid_size(size: (i64, i64)) -> bool {
        (MIN_SIDE..=MAX_SIDE).contains(&size.0) && (MIN_SIDE..=MAX_SIDE).contains(&size.1)
    }

    /// Change the slide size to `size` (EMU), moving and scaling the content
    /// of every slide, layout and master as `mode` says. `false` when the
    /// size is out of range or is the one already.
    pub fn set_slide_size(&mut self, size: (i64, i64), mode: SizeScale) -> bool {
        if !Self::is_valid_size(size) || size == self.size {
            return false;
        }
        let map = SizeMap::between(self.size, size, mode);
        for slide in &mut self.slides {
            scale_slide(slide, &map);
        }
        for layout in &mut self.layouts {
            scale_slide(&mut layout.slide, &map);
            for shape in &mut layout.footers {
                scale_shape(shape, &map);
            }
        }
        self.size = size;
        self.size_map = self.size_map.then(map);
        true
    }
}

/// Move and scale everything on a slide.
pub fn scale_slide(slide: &mut Slide, map: &SizeMap) {
    for shape in &mut slide.shapes {
        scale_shape(shape, map);
    }
    if map.scale != 1.0 {
        let mut look = (*slide.look).clone();
        let mut levels = (*look.text).clone();
        for level in &mut levels {
            level.size = scale_points(level.size, map.scale);
        }
        look.text = Arc::new(levels);
        slide.look = Arc::new(look);
    }
}

/// Move and scale a shape (and what was read of it).
pub fn scale_shape(shape: &mut Shape, map: &SizeMap) {
    shape.frame = map.frame(shape.frame);
    if let Some(source) = shape.source.as_mut() {
        source.frame = map.frame(source.frame);
        if let Some([sx, sy, dx, dy]) = source.group.as_mut() {
            *sx *= map.scale;
            *sy *= map.scale;
            *dx = map.scale * *dx + map.dx;
            *dy = map.scale * *dy + map.dy;
        }
    }
    if let Some(table) = shape.table.as_mut() {
        scale_table(table, map);
    }
    if map.scale != 1.0 {
        scale_text(shape, map.scale);
    }
}

/// A font size scaled by `scale`: hundredths of a point, between 1 and 4000.
pub fn scale_points(size: f32, scale: f64) -> f32 {
    let scaled = (f64::from(size) * scale * 100.0).round() / 100.0;
    scaled.clamp(1.0, 4000.0) as f32
}

fn scale_body(body: &mut TextBody, scale: f64) {
    for paragraph in &mut body.paragraphs {
        for run in paragraph.runs.iter_mut().chain([&mut paragraph.end]) {
            run.size = scale_points(run.size, scale);
        }
        paragraph.end_size = scale_points(paragraph.end_size, scale);
    }
    if let Some(levels) = body.levels.as_mut() {
        let mut scaled = (**levels).clone();
        for level in &mut scaled {
            level.size = scale_points(level.size, scale);
        }
        *levels = Arc::new(scaled);
    }
}

/// The sizes of the text of a shape (and of its table's cells) and the
/// width of its outline, by `scale`.
fn scale_text(shape: &mut Shape, scale: f64) {
    if let Some(body) = shape.text.as_mut() {
        scale_body(body, scale);
    }
    if let Some(table) = shape.table.as_mut() {
        for row in &mut table.rows {
            for cell in &mut row.cells {
                if let Some(body) = cell.text.as_mut() {
                    scale_body(body, scale);
                }
            }
        }
        if let Some(levels) = table.base_levels.as_mut() {
            let mut scaled = (**levels).clone();
            for level in &mut scaled {
                level.size = scale_points(level.size, scale);
            }
            *levels = Arc::new(scaled);
        }
    }
    let width = |w: i64| (w as f64 * scale).round() as i64;
    if let Some(line) = shape.line.as_mut() {
        line.width = width(line.width);
    }
    if let Some(line) = shape.source.as_mut().and_then(|s| s.look.line.as_mut()) {
        line.width = width(line.width);
    }
}

fn scale_table(table: &mut Table, map: &SizeMap) {
    let scale = |table: &mut Table| {
        for width in &mut table.columns {
            *width = map.length(*width);
        }
        for row in &mut table.rows {
            row.height = map.length(row.height);
        }
    };
    scale(table);
    if let Some(source) = table.source.as_ref() {
        let mut original = source.original.clone();
        scale(&mut original);
        table.source = Some(Arc::new(crate::TableSource { original }));
    }
}

/// What a slide's background is set to.
#[derive(Clone, Debug, PartialEq)]
pub enum BackgroundFill {
    /// The layout's (the slide has no background of its own).
    Layout,
    Solid(Rgba),
    /// Two or more stops (position 0 to 1, colour) and the direction in
    /// degrees, clockwise from left to right.
    Gradient {
        stops: Vec<(f32, Rgba)>,
        angle: f64,
    },
    /// A picture stretched over the page: the file's bytes (PNG, JPEG ...).
    Picture(Arc<[u8]>),
}

impl BackgroundFill {
    /// The fill the background gets, `None` for [`BackgroundFill::Layout`]
    /// and for one that cannot be drawn (a gradient with fewer than two
    /// stops, a picture without bytes).
    pub fn fill(&self) -> Option<Fill> {
        match self {
            BackgroundFill::Layout => None,
            BackgroundFill::Solid(color) => Some(Fill::Solid(*color)),
            BackgroundFill::Gradient { stops, angle } => {
                if stops.len() < 2 {
                    return None;
                }
                let mut stops: Vec<(f32, Rgba)> = stops
                    .iter()
                    .map(|(at, color)| (at.clamp(0.0, 1.0), *color))
                    .collect();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                Some(Fill::linear(stops, angle.rem_euclid(360.0)))
            }
            BackgroundFill::Picture(image) => {
                (!image.is_empty()).then(|| Fill::Picture(PictureFill::new(image.clone())))
            }
        }
    }
}

/// Give `slide` a background of its own, or (for [`BackgroundFill::Layout`])
/// take its own away so that it has its layout's. Returns whether anything
/// changed; `false` too for a fill that cannot be drawn.
pub fn set_background(slide: &mut Slide, layout: Option<&Layout>, fill: &BackgroundFill) -> bool {
    match fill {
        BackgroundFill::Layout => {
            let inherited = layout.and_then(|l| l.slide.background.clone());
            if !slide.background_own && slide.background == inherited {
                return false;
            }
            slide.background_own = false;
            slide.background = inherited;
            true
        }
        other => {
            let Some(new) = other.fill() else {
                return false;
            };
            if slide.background_own && slide.background.as_ref() == Some(&new) {
                return false;
            }
            slide.background_own = true;
            slide.background = Some(new);
            true
        }
    }
}

/// Hide or show the graphics of the layout and master on `slide`: the
/// shapes it inherits are taken out, or put back from `layout`. Returns
/// whether the flag changed.
pub fn set_hide_background_graphics(
    slide: &mut Slide,
    layout: Option<&Layout>,
    hide: bool,
) -> bool {
    if slide.hide_background_graphics == hide {
        return false;
    }
    slide.hide_background_graphics = hide;
    slide.shapes.retain(|s| !s.inherited);
    if !hide && let Some(layout) = layout {
        let inherited: Vec<Shape> = layout
            .slide
            .shapes
            .iter()
            .filter(|s| s.inherited)
            .cloned()
            .collect();
        slide.shapes.splice(0..0, inherited);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Geometry, Role};

    fn shape(x: i64, y: i64, w: i64, h: i64) -> Shape {
        Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape)
    }

    #[test]
    fn fit_scales_by_the_smaller_ratio_and_centres() {
        // 16:9 to 4:3: the width shrinks to three quarters.
        let map = SizeMap::between(WIDESCREEN, STANDARD, SizeScale::Fit);
        assert_eq!(map.scale, 0.75);
        // The old page's height becomes three quarters of the new one's.
        assert_eq!(map.y(0), (6_858_000.0 * 0.25 / 2.0) as i64);
        assert_eq!(map.x(0), 0);
        let wide = SizeMap::between(STANDARD, WIDESCREEN, SizeScale::Fit);
        assert_eq!(wide.scale, 1.0);
        assert_eq!(wide.x(0), (12_192_000 - 9_144_000) / 2);
    }

    #[test]
    fn keep_only_centres() {
        let map = SizeMap::between(STANDARD, WIDESCREEN, SizeScale::Keep);
        assert_eq!(map.scale, 1.0);
        assert_eq!(map.frame(Frame::new(100, 200, 300, 400)).width, 300);
        assert_eq!(map.x(0), 1_524_000);
        assert_eq!(map.y(5), 5);
    }

    #[test]
    fn a_size_change_moves_shapes_and_what_was_read_of_them() {
        let mut presentation = Presentation::default();
        let mut slide = Slide::default();
        let mut s = shape(1_000_000, 1_000_000, 2_000_000, 1_000_000);
        s.source = Some(crate::ShapeSource {
            frame: s.frame,
            group: Some([1.0, 1.0, 10.0, 20.0]),
            ..Default::default()
        });
        slide.shapes.push(s);
        presentation.slides.push(slide);
        assert!(!presentation.set_slide_size(WIDESCREEN, SizeScale::Fit));
        assert!(!presentation.set_slide_size((100, 100), SizeScale::Fit));
        assert!(presentation.set_slide_size(STANDARD, SizeScale::Fit));
        let moved = &presentation.slides[0].shapes[0];
        assert_eq!(moved.frame.width, 1_500_000);
        assert_eq!(moved.source.as_ref().unwrap().frame, moved.frame);
        let group = moved.source.as_ref().unwrap().group.unwrap();
        assert_eq!(group[0], 0.75);
        assert_eq!(presentation.size, STANDARD);
        // Two changes compose.
        assert!(presentation.set_slide_size(WIDESCREEN, SizeScale::Fit));
        assert!((presentation.size_map.scale - 0.75).abs() < 1e-9);
    }

    #[test]
    fn backgrounds_are_own_or_the_layouts() {
        let mut slide = Slide::default();
        let mut layout = crate::Layout {
            name: "x".into(),
            part: "x".into(),
            slide: Slide::default(),
            kind: None,
            footers: Vec::new(),
            hf: Default::default(),
        };
        layout.slide.background = Some(Fill::Solid([1, 2, 3, 255]));
        slide.background = layout.slide.background.clone();
        let red = BackgroundFill::Solid([255, 0, 0, 255]);
        assert!(set_background(&mut slide, Some(&layout), &red));
        assert!(slide.background_own);
        assert!(!set_background(&mut slide, Some(&layout), &red));
        assert!(set_background(
            &mut slide,
            Some(&layout),
            &BackgroundFill::Layout
        ));
        assert!(!slide.background_own);
        assert_eq!(slide.background, layout.slide.background);
        let thin = BackgroundFill::Gradient {
            stops: vec![(0.0, [0; 4])],
            angle: 0.0,
        };
        assert!(!set_background(&mut slide, Some(&layout), &thin));
    }

    #[test]
    fn hiding_the_background_graphics_takes_the_inherited_shapes_out_and_back() {
        let mut inherited = shape(0, 0, 10, 10);
        inherited.inherited = true;
        let mut layout = crate::Layout {
            name: "x".into(),
            part: "x".into(),
            slide: Slide {
                shapes: vec![inherited.clone()],
                ..Default::default()
            },
            kind: None,
            footers: Vec::new(),
            hf: Default::default(),
        };
        layout.slide.shapes[0].inherited = true;
        let mut slide = Slide {
            shapes: vec![inherited, shape(5, 5, 5, 5)],
            ..Default::default()
        };
        assert!(set_hide_background_graphics(
            &mut slide,
            Some(&layout),
            true
        ));
        assert_eq!(slide.shapes.len(), 1);
        assert!(!set_hide_background_graphics(
            &mut slide,
            Some(&layout),
            true
        ));
        assert!(set_hide_background_graphics(
            &mut slide,
            Some(&layout),
            false
        ));
        assert_eq!(slide.shapes.len(), 2);
        assert!(slide.shapes[0].inherited);
    }
}
