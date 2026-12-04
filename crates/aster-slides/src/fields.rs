//! Fields in text: the slide number and the date.
//!
//! A run read from a `a:fld` element remembers its element
//! ([`crate::RunSource::xml`]); [`field_of`] tells what kind of field it is
//! from that. The text of the run is what the file cached. What a field
//! *shows* is worked out when the slide is drawn ([`live_body`]): a slide
//! number field shows the slide's real number (plus the first slide's number
//! minus one), whatever the file cached, and a date field in the common
//! numeric format shows today's date. The model's text and its sources are
//! not touched, so that saving an unedited slide writes the bytes it read.
//! Formats with names of months or days (`datetime2` to `datetime7`) and
//! times show what the file cached: the view cannot translate names.

use crate::{Run, TextBody};

/// What a field is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    SlideNumber,
    /// `datetime1` to `datetime13`; a plain `datetime` is 1.
    DateTime(u8),
    /// Any other field (`slidecount`, `file`, a custom one).
    Other,
}

/// A calendar date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    /// The date of a time given in seconds since 1970-01-01 (UTC).
    pub fn from_unix(seconds: i64) -> Self {
        // Days since the epoch to a civil date (Howard Hinnant's algorithm).
        let days = seconds.div_euclid(86_400) + 719_468;
        let era = days.div_euclid(146_097);
        let doe = days.rem_euclid(146_097);
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let year = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        Self {
            year: (year + i64::from(month <= 2)) as i32,
            month,
            day,
        }
    }

    /// Today in UTC.
    pub fn today() -> Self {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Self::from_unix(seconds)
    }

    fn weekday(&self) -> usize {
        // Sakamoto: 0 is Sunday.
        const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if self.month < 3 {
            self.year - 1
        } else {
            self.year
        };
        ((y + y / 4 - y / 100
            + y / 400
            + T[(self.month.clamp(1, 12) - 1) as usize]
            + self.day as i32)
            .rem_euclid(7)) as usize
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// The kind of a field run, `None` for a run that is not one.
pub fn field_of(run: &Run) -> Option<FieldKind> {
    let xml = &run.source.as_ref()?.xml;
    let open = &xml[..xml.find('>')?];
    let name = open.trim_start_matches('<').split_whitespace().next()?;
    if !(name == "fld" || name.ends_with(":fld")) {
        return None;
    }
    let value = attribute(open, "type").unwrap_or_default();
    Some(match value.as_str() {
        "slidenum" => FieldKind::SlideNumber,
        "datetime" => FieldKind::DateTime(1),
        other => match other
            .strip_prefix("datetime")
            .and_then(|n| n.parse::<u8>().ok())
        {
            Some(n @ 1..=13) => FieldKind::DateTime(n),
            _ => FieldKind::Other,
        },
    })
}

/// The value of an attribute in an element's opening tag.
fn attribute(open: &str, name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let pattern = format!(" {name}={quote}");
        if let Some(at) = open.find(&pattern) {
            let rest = &open[at + pattern.len()..];
            return Some(rest[..rest.find(quote)?].to_owned());
        }
    }
    None
}

/// The date in the field's format `kind` (1 to 13) for text in `language`
/// (`en-US`, `ja-JP` ...), as far as it can be shown without names of
/// months and days: `datetime1` (the short date). `None` for the others:
/// they show what the file cached.
pub fn date_text(kind: u8, date: Date, language: &str) -> Option<String> {
    if kind != 1 {
        return None;
    }
    let lang = language.to_ascii_lowercase();
    let (y, m, d) = (date.year, date.month, date.day);
    if lang.starts_with("ja") || lang.starts_with("zh") || lang.starts_with("ko") {
        Some(format!("{y}/{m}/{d}"))
    } else if lang.is_empty() || lang.starts_with("en-us") || lang == "en" {
        Some(format!("{m}/{d}/{y}"))
    } else {
        None
    }
}

/// The date in English for a new date field of format `kind` (1 to 9): the
/// text the field caches (PowerPoint shows its own again on opening). Times
/// are not known here, and show as the date.
pub fn english_date(kind: u8, date: Date) -> String {
    let (y, m, d) = (date.year, date.month as usize, date.day);
    let month = MONTHS[(m.clamp(1, 12)) - 1];
    let short = &month[..3];
    let weekday = DAYS[date.weekday()];
    match kind {
        2 => format!("{weekday}, {month} {d:02}, {y}"),
        3 => format!("{d:02} {month} {y}"),
        4 => format!("{month} {d:02}, {y}"),
        5 => format!("{d:02}-{short}-{:02}", y.rem_euclid(100)),
        6 => format!("{month} {:02}", y.rem_euclid(100)),
        7 => format!("{short}-{:02}", y.rem_euclid(100)),
        _ => format!("{m}/{d}/{y}"),
    }
}

/// The body as it is shown on slide number `number` on `today`: with the
/// slide number fields showing the number and the short date fields the
/// date. `None` when nothing in it changes.
pub fn live_body(body: &TextBody, number: u32, today: Date) -> Option<TextBody> {
    let mut out: Option<TextBody> = None;
    for (p, paragraph) in body.paragraphs.iter().enumerate() {
        for (r, run) in paragraph.runs.iter().enumerate() {
            let Some(kind) = field_of(run) else { continue };
            let text = match kind {
                FieldKind::SlideNumber => Some(number.to_string()),
                FieldKind::DateTime(n) => {
                    let language = language_of(run);
                    date_text(n, today, &language)
                }
                FieldKind::Other => None,
            };
            if let Some(text) = text.filter(|t| *t != run.text) {
                out.get_or_insert_with(|| body.clone()).paragraphs[p].runs[r].text = text;
            }
        }
    }
    out
}

/// The `lang` of a field run's properties, `en-US` when it has none.
fn language_of(run: &Run) -> String {
    run.source
        .as_ref()
        .and_then(|s| {
            let at = s.props.find('>').map_or(s.props.len(), |i| i);
            attribute(&s.props[..at], "lang")
        })
        .unwrap_or_else(|| "en-US".to_owned())
}

/// A field run as a new one is made, with the look of `base` (its text and
/// source are not used): the element is `a:fld` of type `kind`, whose cached
/// text is `text`.
pub fn new_field_run(kind: &str, text: &str, base: &Run, id: &str) -> Run {
    let props = "<a:rPr lang=\"en-US\"/>".to_owned();
    let xml = format!(
        "<a:fld id=\"{id}\" type=\"{kind}\">{props}<a:t>{}</a:t></a:fld>",
        escape(text)
    );
    let mut run = Run {
        text: text.to_owned(),
        source: None,
        ..base.clone()
    };
    run.source = Some(std::sync::Arc::new(crate::RunSource {
        xml,
        props,
        original: run.clone(),
        own_size: false,
        own_bold: false,
        own_italic: false,
        own_color: false,
    }));
    run
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A GUID in the form PowerPoint writes field ids in, made from `seed`.
pub fn guid(seed: u64) -> String {
    // Two rounds of a 64-bit mixer give 128 bits.
    let mix = |mut x: u64| {
        x ^= x >> 30;
        x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x ^= x >> 27;
        x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    };
    let a = mix(seed);
    let b = mix(a ^ 0x9e37_79b9_7f4a_7c15);
    format!(
        "{{{:08X}-{:04X}-4{:03X}-{:X}{:03X}-{:012X}}}",
        (a >> 32) as u32,
        (a >> 16) as u16,
        (a & 0xFFF) as u16,
        8 + (b >> 60) as u8 % 4,
        ((b >> 48) & 0xFFF) as u16,
        b & 0xFFFF_FFFF_FFFF
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Paragraph, RunSource};
    use std::sync::Arc;

    fn field(kind: &str, text: &str) -> Run {
        let mut run = Run::new(text, 12.0);
        run.source = Some(Arc::new(RunSource {
            xml: format!(
                "<a:fld id=\"{{X}}\" type=\"{kind}\"><a:rPr lang=\"ja-JP\"/><a:t>{text}</a:t></a:fld>"
            ),
            props: "<a:rPr lang=\"ja-JP\"/>".into(),
            original: run.clone(),
            own_size: false,
            own_bold: false,
            own_italic: false,
            own_color: false,
        }));
        run
    }

    #[test]
    fn dates_come_from_seconds() {
        let d = Date::from_unix(0);
        assert_eq!((d.year, d.month, d.day), (1970, 1, 1));
        let d = Date::from_unix(1_796_342_400);
        assert_eq!((d.year, d.month, d.day), (2026, 12, 4));
        assert_eq!(d.weekday(), 5);
    }

    #[test]
    fn a_slide_number_field_shows_the_real_number_and_a_date_its_format() {
        let body = TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![
                    field("slidenum", "7"),
                    Run::new(" / ", 12.0),
                    field("datetime1", "1/1/2020"),
                    field("datetime2", "Wednesday"),
                ],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        };
        let today = Date {
            year: 2026,
            month: 12,
            day: 4,
        };
        let shown = live_body(&body, 12, today).expect("changes");
        let texts: Vec<&str> = shown.paragraphs[0]
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect();
        // The date's language is Japanese; names stay as cached.
        assert_eq!(texts, ["12", " / ", "2026/12/4", "Wednesday"]);
        // The model is as it was.
        assert_eq!(body.paragraphs[0].runs[0].text, "7");
        let plain = TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![Run::new("7", 12.0)],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        };
        assert!(live_body(&plain, 12, today).is_none());
    }

    #[test]
    fn guids_have_the_shape_powerpoint_writes() {
        let g = guid(7);
        assert_eq!(g.len(), 38);
        assert!(g.starts_with('{') && g.ends_with('}'));
        assert_ne!(g, guid(8));
    }
}
