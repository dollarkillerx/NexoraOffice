//! Bullets, numbering and indents of the selected paragraphs: which
//! bullet character or numbering scheme, where it starts counting, its
//! colour and size, and the left margin and first-line indent of the text.
//!
//! The commands act on the paragraphs of the text with the caret (or the
//! selected range), of the selected shapes and of the selected cells; each
//! is one step of undo and commits a composition first. The queries give
//! what the dialog shows: `None` where there are no paragraphs, and within
//! a state `None` for "the paragraphs differ".

use aster_slides::edit::TextPos;
use aster_slides::{BulletSize, List, Paragraph, Rgba, TextBody};

use super::SlideView;
use super::targets::reduce;

/// The numbering schemes a paragraph can be given (`a:buAutoNum type`): the
/// Latin and Arabic ones, the circled numbers and the East Asian ones the
/// drawing knows.
pub const NUMBER_SCHEMES: [&str; 25] = [
    "arabicPeriod",
    "arabicParenR",
    "arabicParenBoth",
    "arabicPlain",
    "romanUcPeriod",
    "romanLcPeriod",
    "alphaUcPeriod",
    "alphaLcPeriod",
    "alphaUcParenR",
    "alphaLcParenR",
    "alphaUcParenBoth",
    "alphaLcParenBoth",
    "romanUcParenR",
    "romanLcParenR",
    "romanUcParenBoth",
    "romanLcParenBoth",
    "circleNumDbPlain",
    "circleNumWdWhitePlain",
    "circleNumWdBlackPlain",
    "arabicDbPeriod",
    "arabicDbPlain",
    "ea1ChsPeriod",
    "ea1ChsPlain",
    "ea1JpnChsDbPeriod",
    "ea1JpnKorPeriod",
];

/// The bullet of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub enum BulletChoice {
    None,
    /// A character, drawn in `font` (`None`: Arial, PowerPoint's choice
    /// for the usual bullets).
    Char {
        text: String,
        font: Option<String>,
    },
    /// Numbers of a scheme (one of [`NUMBER_SCHEMES`]) counting from
    /// `start` (1 to 32767).
    Number {
        scheme: String,
        start: u32,
    },
}

/// What a bullet dialog shows for the selected paragraphs.
#[derive(Clone, Debug, PartialEq)]
pub struct BulletState {
    /// `None`: the paragraphs differ.
    pub choice: Option<BulletChoice>,
    /// The bullet colour: outer `None` when they differ, inner `None` for
    /// the colour of the text.
    pub color: Option<Option<Rgba>>,
    /// `None`: they differ.
    pub size: Option<BulletSize>,
}

/// What a dialog of indents shows: the left margin of the text and the
/// indent of the first line (negative for a hanging one), EMU; `None` where
/// the paragraphs differ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndentState {
    pub left: Option<i64>,
    pub first_line: Option<i64>,
}

/// Where a bullet hangs when a paragraph that had none gets one: PowerPoint's
/// 0.375 inch.
const BULLET_MARGIN: i64 = 342_900;
/// The most an indent can be, EMU.
const MAX_INDENT: i64 = 51_206_400;

fn choice_of(paragraph: &Paragraph) -> BulletChoice {
    match &paragraph.list {
        None => BulletChoice::None,
        Some(List::Char(text)) => BulletChoice::Char {
            text: text.clone(),
            font: paragraph.bullet_look.font.clone(),
        },
        Some(List::Number(scheme, start)) => BulletChoice::Number {
            scheme: scheme.clone(),
            start: *start,
        },
    }
}

/// The paragraphs of a range of a body.
fn paragraphs(body: &TextBody, start: TextPos, end: TextPos) -> Vec<&Paragraph> {
    body.paragraphs_in(start, end)
        .filter_map(|i| body.paragraphs.get(i))
        .collect()
}

impl SlideView {
    /// What the bullet dialog shows for the selected paragraphs; `None`
    /// when there is no text to act on.
    pub fn bullet_state(&self) -> Option<BulletState> {
        let all = self.gather(|body, start, end| {
            paragraphs(body, start, end)
                .into_iter()
                .map(|p| (choice_of(p), p.bullet_look.color, p.bullet_look.size))
                .collect()
        });
        let choice = reduce(all.iter().map(|a| a.0.clone()).collect())?;
        let color = reduce(all.iter().map(|a| a.1).collect())?;
        let size = reduce(all.iter().map(|a| a.2).collect())?;
        Some(BulletState {
            choice,
            color,
            size,
        })
    }

    /// Give the selected paragraphs a bullet, numbering or none. False
    /// where there is no text, nothing changes, or the choice is not valid
    /// (an empty or control character; a numbering scheme that is not one of
    /// [`NUMBER_SCHEMES`]). A paragraph that gets a bullet and has no margin
    /// gets a hanging one; one that loses its bullet and hangs it goes back
    /// to what its level gives.
    pub fn set_bullet(&mut self, choice: BulletChoice) -> bool {
        let choice = match choice {
            BulletChoice::None => choice,
            BulletChoice::Char { text, font } => {
                let text: String = text.chars().filter(|c| !c.is_control()).take(8).collect();
                let font = font
                    .map(|f| f.chars().filter(|c| !c.is_control()).collect::<String>())
                    .filter(|f| !f.trim().is_empty() && f.len() <= 200);
                if text.trim().is_empty() {
                    self.commit_preedit();
                    return false;
                }
                BulletChoice::Char { text, font }
            }
            BulletChoice::Number { scheme, start } => {
                if !NUMBER_SCHEMES.contains(&scheme.as_str()) {
                    self.commit_preedit();
                    return false;
                }
                BulletChoice::Number {
                    scheme,
                    start: start.clamp(1, 32_767),
                }
            }
        };
        self.edit_text(move |body, start, end| {
            let levels = body.level_looks();
            let mut changed = false;
            for i in body.paragraphs_in(start, end) {
                let Some(paragraph) = body.paragraphs.get_mut(i) else {
                    continue;
                };
                let level = &levels[usize::from(paragraph.level.min(8))];
                let before = (paragraph.list.clone(), paragraph.bullet_look.clone());
                let (margin, indent) = (paragraph.margin, paragraph.indent);
                match &choice {
                    BulletChoice::None => {
                        paragraph.list = None;
                        if paragraph.indent < 0 && level.list.is_none() {
                            paragraph.margin = level.margin;
                            paragraph.indent = level.indent;
                        }
                    }
                    BulletChoice::Char { text, font } => {
                        paragraph.list = Some(List::Char(text.clone()));
                        paragraph.bullet_look.font = Some(font.clone().unwrap_or("Arial".into()));
                        hang(paragraph);
                    }
                    BulletChoice::Number { scheme, start } => {
                        paragraph.list = Some(List::Number(scheme.clone(), *start));
                        paragraph.bullet_look.font = level.bullet.font.clone();
                        hang(paragraph);
                    }
                }
                changed |= before != (paragraph.list.clone(), paragraph.bullet_look.clone())
                    || (margin, indent) != (paragraph.margin, paragraph.indent);
            }
            body.renumber();
            changed
        })
    }

    /// Colour the bullets of the selected paragraphs; `None` follows the
    /// text.
    pub fn set_bullet_color(&mut self, color: Option<Rgba>) -> bool {
        self.edit_text(move |body, start, end| {
            let mut changed = false;
            for i in body.paragraphs_in(start, end) {
                if let Some(p) = body.paragraphs.get_mut(i)
                    && p.bullet_look.color != color
                {
                    p.bullet_look.color = color;
                    changed = true;
                }
            }
            changed
        })
    }

    /// Size the bullets of the selected paragraphs: as the text, a share of
    /// it (0.25 to 4.0) or points (1 to 4000).
    pub fn set_bullet_size(&mut self, size: BulletSize) -> bool {
        let size = match size {
            BulletSize::Text => size,
            BulletSize::Percent(share) if share.is_finite() => {
                BulletSize::Percent(share.clamp(0.25, 4.0))
            }
            BulletSize::Points(points) if points.is_finite() => {
                BulletSize::Points(points.clamp(1.0, 4_000.0))
            }
            _ => {
                self.commit_preedit();
                return false;
            }
        };
        self.edit_text(move |body, start, end| {
            let mut changed = false;
            for i in body.paragraphs_in(start, end) {
                if let Some(p) = body.paragraphs.get_mut(i)
                    && p.bullet_look.size != size
                {
                    p.bullet_look.size = size;
                    changed = true;
                }
            }
            changed
        })
    }

    /// The left margin and first-line indent of the selected paragraphs.
    pub fn indent_state(&self) -> Option<IndentState> {
        let all = self.gather(|body, start, end| {
            paragraphs(body, start, end)
                .into_iter()
                .map(|p| (p.margin, p.indent))
                .collect()
        });
        let left = reduce(all.iter().map(|a| a.0).collect())?;
        let first_line = reduce(all.iter().map(|a| a.1).collect())?;
        Some(IndentState { left, first_line })
    }

    /// Set the left margin of the text and the indent of the first line of
    /// the selected paragraphs, EMU: `left` 0 to 56 inches, `first_line`
    /// from minus `left` (the bullet at the edge) to 56 inches; a hanging
    /// indent is negative. Values outside are brought inside. False where
    /// there is no text or nothing changes.
    pub fn set_indent(&mut self, left: i64, first_line: i64) -> bool {
        let left = left.clamp(0, MAX_INDENT);
        let first_line = first_line.clamp(-left, MAX_INDENT);
        self.edit_text(move |body, start, end| {
            let mut changed = false;
            for i in body.paragraphs_in(start, end) {
                if let Some(p) = body.paragraphs.get_mut(i)
                    && (p.margin, p.indent) != (left, first_line)
                {
                    p.margin = left;
                    p.indent = first_line;
                    changed = true;
                }
            }
            changed
        })
    }
}

/// A paragraph that gets a bullet and has no margin hangs it.
fn hang(paragraph: &mut Paragraph) {
    if paragraph.margin == 0 && paragraph.indent == 0 {
        paragraph.margin = BULLET_MARGIN;
        paragraph.indent = -BULLET_MARGIN;
    }
}
