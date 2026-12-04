//! The text properties beyond bold, italic, size and colour: kinds of
//! underline, capitals, how a bullet looks, how a text box fits its text,
//! and changes of case.

use crate::Rgba;

/// How an underlined run is underlined (`a:rPr u`). The file has more kinds
/// (heavy dotted, long dashes, double wavy ...): they are read as the
/// nearest of these, and a run that is not changed keeps its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnderlineKind {
    #[default]
    Single,
    Double,
    /// `heavy`: twice as thick.
    Thick,
    Dotted,
    Dashed,
    Wavy,
}

impl UnderlineKind {
    /// The kind a value of `u` stands for; `None` for `none` and for what
    /// is not a kind of underline.
    pub fn from_file(value: &str) -> Option<Self> {
        Some(match value {
            "sng" | "words" => Self::Single,
            "dbl" => Self::Double,
            "heavy" => Self::Thick,
            "dotted" | "dottedHeavy" => Self::Dotted,
            "dash" | "dashHeavy" | "dashLong" | "dashLongHeavy" | "dotDash" | "dotDashHeavy"
            | "dotDotDash" | "dotDotDashHeavy" => Self::Dashed,
            "wavy" | "wavyHeavy" | "wavyDbl" => Self::Wavy,
            _ => return None,
        })
    }

    /// The value of `u` that writes it.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Single => "sng",
            Self::Double => "dbl",
            Self::Thick => "heavy",
            Self::Dotted => "dotted",
            Self::Dashed => "dash",
            Self::Wavy => "wavy",
        }
    }
}

/// Capital letters for lower case text (`a:rPr cap`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Caps {
    #[default]
    None,
    /// All capitals.
    All,
    /// Small capitals: lower case letters are drawn as capitals of a
    /// smaller size.
    Small,
}

impl Caps {
    pub fn from_file(value: &str) -> Self {
        match value {
            "all" => Self::All,
            "small" => Self::Small,
            _ => Self::None,
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::All => "all",
            Self::Small => "small",
        }
    }
}

/// The size of a bullet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum BulletSize {
    /// As the text (`a:buSzTx`).
    #[default]
    Text,
    /// A share of the text's size: 1.0 is as big, 0.8 is 80 percent
    /// (`a:buSzPct`).
    Percent(f32),
    /// Points (`a:buSzPts`).
    Points(f32),
}

impl BulletSize {
    /// The size in points of a bullet at the head of text of `text` points.
    pub fn points(self, text: f32) -> f32 {
        match self {
            Self::Text => text,
            Self::Percent(share) => text * share.clamp(0.25, 4.0),
            Self::Points(points) => points.clamp(1.0, 4_000.0),
        }
    }
}

/// How the bullet or number of a paragraph is drawn, besides what it says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BulletLook {
    /// `None`: the colour of the text (`a:buClrTx`).
    pub color: Option<Rgba>,
    pub size: BulletSize,
    /// The typeface of the bullet character (`a:buFont`); `None`: the
    /// text's.
    pub font: Option<String>,
}

/// What "resize" does to a text box when its text does not fit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutoFit {
    /// The text may overflow the shape (`a:noAutofit`).
    #[default]
    None,
    /// The text shrinks to fit (`a:normAutofit`).
    Shrink,
    /// The shape grows and shrinks with the text (`a:spAutoFit`).
    Grow,
}

/// A change of case of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseChange {
    Upper,
    Lower,
    /// The first letter of each word a capital, the rest as it is.
    Title,
    /// The first letter of each sentence a capital, the rest lower case.
    Sentence,
    /// Capitals become lower case and the other way round.
    Toggle,
}

impl CaseChange {
    /// What each character of `text` becomes (a character may become
    /// several, or itself). `at_sentence_start`: the text begins a
    /// sentence.
    pub fn map(self, text: &str, at_sentence_start: bool) -> Vec<String> {
        let mut out = Vec::with_capacity(text.len());
        let mut word_start = true;
        let mut sentence_start = at_sentence_start;
        for c in text.chars() {
            let upper = || c.to_uppercase().collect::<String>();
            let lower = || c.to_lowercase().collect::<String>();
            let changed = match self {
                Self::Upper => upper(),
                Self::Lower => lower(),
                Self::Toggle => {
                    if c.is_lowercase() {
                        upper()
                    } else if c.is_uppercase() {
                        lower()
                    } else {
                        c.to_string()
                    }
                }
                Self::Title => {
                    if c.is_alphabetic() && word_start {
                        upper()
                    } else {
                        c.to_string()
                    }
                }
                Self::Sentence => {
                    if c.is_alphabetic() && sentence_start {
                        upper()
                    } else if c.is_alphabetic() {
                        lower()
                    } else {
                        c.to_string()
                    }
                }
            };
            out.push(changed);
            // A word goes on through letters, digits and apostrophes.
            if c.is_alphanumeric() || c == '\'' || c == '\u{2019}' {
                word_start = false;
            } else {
                word_start = true;
            }
            if c.is_alphanumeric() {
                sentence_start = false;
            } else if matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '\n') {
                sentence_start = true;
            }
        }
        out
    }

    /// Whether text that follows `before` begins a sentence: nothing (or
    /// only blanks) before it, or a sentence end.
    pub fn starts_sentence(before: &str) -> bool {
        before
            .trim_end()
            .chars()
            .next_back()
            .is_none_or(|c| matches!(c, '.' | '!' | '?' | '。' | '！' | '？'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(change: CaseChange, text: &str, start: bool) -> String {
        change.map(text, start).concat()
    }

    #[test]
    fn case_changes_are_unicode_aware() {
        assert_eq!(run(CaseChange::Upper, "straße ñ 你好", true), "STRASSE Ñ 你好");
        assert_eq!(run(CaseChange::Lower, "ÀÉÎ Σ", true), "àéî σ");
        assert_eq!(run(CaseChange::Toggle, "aBc ÄÖ", true), "AbC äö");
        assert_eq!(
            run(CaseChange::Title, "the quick don't fox", true),
            "The Quick Don't Fox"
        );
        assert_eq!(
            run(CaseChange::Sentence, "HELLO there. who ARE you? fine", true),
            "Hello there. Who are you? Fine"
        );
        assert_eq!(run(CaseChange::Sentence, "ABC", false), "abc");
    }

    #[test]
    fn a_sentence_starts_after_an_end_mark_or_at_the_start() {
        assert!(CaseChange::starts_sentence(""));
        assert!(CaseChange::starts_sentence("One. "));
        assert!(CaseChange::starts_sentence("終わり。"));
        assert!(!CaseChange::starts_sentence("One, "));
    }

    #[test]
    fn underline_kinds_round_trip_through_their_names() {
        for kind in [
            UnderlineKind::Single,
            UnderlineKind::Double,
            UnderlineKind::Thick,
            UnderlineKind::Dotted,
            UnderlineKind::Dashed,
            UnderlineKind::Wavy,
        ] {
            assert_eq!(UnderlineKind::from_file(kind.file_name()), Some(kind));
        }
        assert_eq!(UnderlineKind::from_file("none"), None);
        assert_eq!(UnderlineKind::from_file("wavyDbl"), Some(UnderlineKind::Wavy));
        assert_eq!(Caps::from_file("small"), Caps::Small);
        assert_eq!(Caps::from_file("junk"), Caps::None);
    }

    #[test]
    fn a_bullet_is_sized_from_the_text_within_bounds() {
        assert_eq!(BulletSize::Text.points(20.0), 20.0);
        assert_eq!(BulletSize::Percent(0.5).points(20.0), 10.0);
        assert_eq!(BulletSize::Percent(100.0).points(20.0), 80.0);
        assert_eq!(BulletSize::Points(12.0).points(20.0), 12.0);
    }
}
